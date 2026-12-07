use std::cmp::Ordering;
use std::fmt::Write;

use graphula_ir::{Outcome, Rational};

use crate::calibrate::{format_pct, TuneReport};
use crate::engine::{Atlas, BoundaryKind};
use crate::optimize::{FlipReport2D, OptimizeReport1D, OptimizeReport2D};
use crate::poly2d::{Atlas2D, CellFormula2D};
use crate::pwa::{CellFormula, ScalarValue};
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
    let quoted = graphula_ir::json::escape_json_string(s);
    let inner = &quoted[1..quoted.len() - 1];
    let mut out = String::with_capacity(inner.len());
    for ch in inner.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out
}

/// Client-side HTML escaper injected into every exported page's `<script>`. Inspector panels
/// build markup from the embedded detail JSON, whose strings (output ids, branch ids, citations,
/// record ids) come from user-supplied graphs and records; they must be escaped at the
/// `innerHTML` sink because `json_escape` only protects the enclosing `<script>` element.
const JS_HTML_ESCAPE: &str = r#"function esc(v) { return String(v).replace(/[&<>"']/g, ch => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[ch]); }"#;

/// Formats exact rationals cleanly for human eyes: exact integers/decimals stay concise,
/// while non-terminating fractions show a 2-decimal summary alongside the exact fraction.
pub fn format_human_rational(r: Rational) -> String {
    let exact = r.to_exact_string();
    if exact.contains('/') {
        format!("{} (exact: {})", r.to_fixed_decimal(2), exact)
    } else {
        exact
    }
}

fn format_tick(r: Rational) -> String {
    let exact = r.to_exact_string();
    if exact.contains('/') {
        r.to_fixed_decimal(2)
    } else {
        exact
    }
}

fn palette(idx: usize) -> &'static str {
    const COLORS: &[&str] = &[
        "#3b82f6", "#06b6d4", "#10b981", "#f59e0b", "#ef4444", "#8b5cf6", "#ec4899", "#6366f1",
        "#14b8a6", "#eab308", "#f97316", "#a855f7",
    ];
    COLORS[idx % COLORS.len()]
}

fn project_x(val: Rational, lo: Rational, span: Rational, px_lo: i128, px_span: i128) -> String {
    if span.is_zero() {
        return px_lo.to_string();
    }
    let rel = val
        .checked_sub(lo)
        .and_then(|d| d.checked_div(span))
        .unwrap_or(Rational::ZERO);
    let px = Rational::from_int(px_lo)
        .checked_add(
            rel.checked_mul(Rational::from_int(px_span))
                .unwrap_or(Rational::ZERO),
        )
        .unwrap_or(Rational::from_int(px_lo));
    px.to_fixed_decimal(2)
}

fn project_y_inv(
    val: Rational,
    lo: Rational,
    span: Rational,
    px_bottom: i128,
    px_height: i128,
) -> String {
    if span.is_zero() {
        return (px_bottom - px_height / 2).to_string();
    }
    let rel = val
        .checked_sub(lo)
        .and_then(|d| d.checked_div(span))
        .unwrap_or(Rational::ZERO);
    let px = Rational::from_int(px_bottom)
        .checked_sub(
            rel.checked_mul(Rational::from_int(px_height))
                .unwrap_or(Rational::ZERO),
        )
        .unwrap_or(Rational::from_int(px_bottom));
    px.to_fixed_decimal(2)
}

fn pick_curve_output(atlas: &Atlas, opt: Option<&OptimizeReport1D>) -> Option<String> {
    if let Some(o) = opt {
        if atlas.regimes.iter().any(|r| {
            matches!(
                r.outputs.get(&o.objective).map(|x| &x.formula),
                Some(Outcome::Determined(CellFormula::Num(_)))
            )
        }) {
            return Some(o.objective.clone());
        }
    }
    for reg in &atlas.regimes {
        for (oid, ro) in &reg.outputs {
            if matches!(ro.formula, Outcome::Determined(CellFormula::Num(_))) {
                return Some(oid.clone());
            }
        }
    }
    None
}

/// Generates a zero-dependency, self-contained interactive HTML + SVG explorer for a 1D regime atlas,
/// plotting both the true piecewise-linear numeric curve (with explicit vertical cliff drops and
/// open/closed endpoints) and the synchronized clickable regime strip.
pub fn render_atlas_1d_html(atlas: &Atlas, opt: Option<&OptimizeReport1D>) -> String {
    let span = atlas.hi.checked_sub(atlas.lo).unwrap_or(Rational::ONE);
    let curve_node = pick_curve_output(atlas, opt);

    // Build true piecewise-linear SVG curve if a numeric output is available.
    let mut curve_svg_section = String::new();
    if let Some(ref y_node) = curve_node {
        let mut ys: Vec<Rational> = Vec::new();
        for reg in &atlas.regimes {
            if let Some(ro) = reg.outputs.get(y_node) {
                if let Outcome::Determined(ScalarValue::Num(v)) = ro.at_lo {
                    ys.push(v);
                }
                if let Outcome::Determined(ScalarValue::Num(v)) = ro.at_hi {
                    ys.push(v);
                }
            }
        }
        if let (Some(&min_y_raw), Some(&max_y_raw)) = (ys.iter().min(), ys.iter().max()) {
            let raw_span = max_y_raw.checked_sub(min_y_raw).unwrap_or(Rational::ZERO);
            let pad = if raw_span.is_zero() {
                Rational::from_int(1)
            } else {
                raw_span
                    .checked_div(Rational::from_int(10))
                    .unwrap_or(Rational::ONE)
            };
            let y_lo = min_y_raw.checked_sub(pad).unwrap_or(min_y_raw);
            let y_hi = max_y_raw.checked_add(pad).unwrap_or(max_y_raw);
            let y_span = y_hi.checked_sub(y_lo).unwrap_or(Rational::ONE);

            let mut grid = String::new();
            for step in 0..=4i128 {
                let frac = Rational::new(step, 4).unwrap_or(Rational::ZERO);
                let yv = y_lo
                    .checked_add(y_span.checked_mul(frac).unwrap_or(Rational::ZERO))
                    .unwrap_or(y_lo);
                let py = project_y_inv(yv, y_lo, y_span, 240, 200);
                let _ = write!(grid,
                    "<line x1=\"84\" y1=\"{py}\" x2=\"860\" y2=\"{py}\" stroke=\"#1e293b\" stroke-width=\"1\"/>\n\
                     <text x=\"76\" y=\"{py}\" dy=\"4\" fill=\"#94a3b8\" font-size=\"10.5\" font-family=\"monospace\" text-anchor=\"end\">{lbl}</text>\n",
                    py = py,
                    lbl = html_escape(&format_tick(yv))
                );
            }

            let mut segments_svg = String::new();
            for (i, reg) in atlas.regimes.iter().enumerate() {
                if let Some(ro) = reg.outputs.get(y_node) {
                    if let (
                        Outcome::Determined(ScalarValue::Num(y0)),
                        Outcome::Determined(ScalarValue::Num(y1)),
                    ) = (&ro.at_lo, &ro.at_hi)
                    {
                        let x0 = project_x(reg.interval.lo, atlas.lo, span, 84, 776);
                        let x1 = project_x(reg.interval.hi, atlas.lo, span, 84, 776);
                        let py0 = project_y_inv(*y0, y_lo, y_span, 240, 200);
                        let py1 = project_y_inv(*y1, y_lo, y_span, 240, 200);
                        let color = palette(i);
                        let _ = writeln!(segments_svg,
                            "<line class=\"curve-seg\" data-idx=\"{i}\" x1=\"{x0}\" y1=\"{py0}\" x2=\"{x1}\" y2=\"{py1}\" stroke=\"{color}\" stroke-width=\"3.5\" stroke-linecap=\"round\"/>",
                        );
                        let lo_fill = if reg.interval.lo_inc {
                            color
                        } else {
                            "#020617"
                        };
                        let hi_fill = if reg.interval.hi_inc {
                            color
                        } else {
                            "#020617"
                        };
                        let _ = write!(segments_svg,
                            "<circle cx=\"{x0}\" cy=\"{py0}\" r=\"3.8\" fill=\"{lo_fill}\" stroke=\"{color}\" stroke-width=\"1.8\"/>\n\
                             <circle cx=\"{x1}\" cy=\"{py1}\" r=\"3.8\" fill=\"{hi_fill}\" stroke=\"{color}\" stroke-width=\"1.8\"/>\n",
                        );
                    }
                }
            }

            let mut cliffs_svg = String::new();
            for b in &atlas.boundaries {
                let bx = project_x(b.at, atlas.lo, span, 84, 776);
                if b.kind == BoundaryKind::Cliff {
                    let left_y = atlas
                        .regimes
                        .get(b.left_regime)
                        .and_then(|r| r.outputs.get(y_node))
                        .and_then(|o| match o.at_hi {
                            Outcome::Determined(ScalarValue::Num(v)) => Some(v),
                            _ => None,
                        });
                    let right_y = atlas
                        .regimes
                        .get(b.right_regime)
                        .and_then(|r| r.outputs.get(y_node))
                        .and_then(|o| match o.at_lo {
                            Outcome::Determined(ScalarValue::Num(v)) => Some(v),
                            _ => None,
                        });
                    if let (Some(ly), Some(ry)) = (left_y, right_y) {
                        if ly != ry {
                            let ply = project_y_inv(ly, y_lo, y_span, 240, 200);
                            let pry = project_y_inv(ry, y_lo, y_span, 240, 200);
                            let jump = ry.checked_sub(ly).unwrap_or(Rational::ZERO);
                            let _ = write!(cliffs_svg,
                                "<line x1=\"{bx}\" y1=\"{ply}\" x2=\"{bx}\" y2=\"{pry}\" stroke=\"#ef4444\" stroke-width=\"2.5\" stroke-dasharray=\"5,3\"><title>CLIFF @ {at}: Δ{node} = {jump}</title></line>\n\
                                 <text x=\"{bx}\" y=\"26\" fill=\"#f87171\" font-size=\"10.5\" font-family=\"monospace\" text-anchor=\"middle\">CLIFF @ {at} (Δ={jump})</text>\n",
                                bx = bx,
                                ply = ply,
                                pry = pry,
                                at = html_escape(&format_tick(b.at)),
                                node = html_escape(y_node),
                                jump = html_escape(&format_tick(jump)),
                            );
                            continue;
                        }
                    }
                }
                let stroke = match b.kind {
                    BoundaryKind::Cliff => "#ef4444",
                    BoundaryKind::LabelFlip => "#f59e0b",
                    BoundaryKind::StatusChange => "#a855f7",
                    _ => "#334155",
                };
                let _ = writeln!(cliffs_svg,
                    "<line x1=\"{bx}\" y1=\"40\" x2=\"{bx}\" y2=\"240\" stroke=\"{stroke}\" stroke-width=\"1.2\" stroke-dasharray=\"3,3\"><title>{kind} @ {at}</title></line>",
                    bx = bx,
                    stroke = stroke,
                    kind = b.kind.as_str(),
                    at = html_escape(&format_tick(b.at)),
                );
            }

            let mut opt_pt_svg = String::new();
            if let Some(o) = opt {
                if let Some(best) = &o.best {
                    if o.objective == *y_node {
                        let ox = project_x(best.optimal_at, atlas.lo, span, 84, 776);
                        let oy = project_y_inv(best.objective_value, y_lo, y_span, 240, 200);
                        let _ = write!(opt_pt_svg,
                            "<line x1=\"{ox}\" y1=\"40\" x2=\"{ox}\" y2=\"240\" stroke=\"#22c55e\" stroke-width=\"1.5\" stroke-dasharray=\"4,2\"/>\n\
                             <circle cx=\"{ox}\" cy=\"{oy}\" r=\"7\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.2\"><title>Optimum: {ax}={x} => {yn}={y}</title></circle>\n",
                            ox = ox,
                            oy = oy,
                            ax = html_escape(&o.axis),
                            x = html_escape(&format_human_rational(best.optimal_at)),
                            yn = html_escape(y_node),
                            y = html_escape(&format_human_rational(best.objective_value)),
                        );
                    }
                }
            }

            curve_svg_section = format!(
                r##"<div class="card">
    <div class="card-title">Exact Piecewise-Linear Curve: <code>{yn}({ax})</code></div>
    <svg viewBox="0 0 900 272" role="img" aria-label="1D Piecewise-Linear Curve">
      {grid}
      <line x1="84" y1="40" x2="84" y2="240" stroke="#475569" stroke-width="1.2"/>
      <line x1="84" y1="240" x2="860" y2="240" stroke="#475569" stroke-width="1.2"/>
      {cliffs}
      {segs}
      {opt_pt}
      <text x="84" y="260" fill="#94a3b8" font-size="11" font-family="monospace">{ax}: {lo}</text>
      <text x="860" y="260" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{hi}</text>
    </svg>
  </div>"##,
                yn = html_escape(y_node),
                ax = html_escape(&atlas.axis),
                grid = grid,
                cliffs = cliffs_svg,
                segs = segments_svg,
                opt_pt = opt_pt_svg,
                lo = html_escape(&format_tick(atlas.lo)),
                hi = html_escape(&format_tick(atlas.hi)),
            );
        }
    }

    let mut svg_rects = String::new();
    let mut rows_html = String::new();
    let mut detail_data = String::from("[");

    for (i, reg) in atlas.regimes.iter().enumerate() {
        let x0 = project_x(reg.interval.lo, atlas.lo, span, 84, 776);
        let w_rat = reg
            .interval
            .hi
            .checked_sub(reg.interval.lo)
            .and_then(|d| d.checked_div(span))
            .and_then(|r| r.checked_mul(Rational::from_int(776)))
            .unwrap_or(Rational::from_int(4));
        let w_px = if w_rat < Rational::from_int(2) {
            "2".to_string()
        } else {
            w_rat.to_fixed_decimal(2)
        };
        let color = palette(i);
        let _ = writeln!(svg_rects,
            "<rect class=\"regime-cell\" data-idx=\"{}\" x=\"{}\" y=\"22\" width=\"{}\" height=\"62\" rx=\"4\" fill=\"{}\" fill-opacity=\"0.78\" stroke=\"#0f172a\" stroke-width=\"1.5\" tabindex=\"0\"/>",
            i, x0, w_px, color
        );

        let mut outs_summary = Vec::new();
        for (oid, ro) in &reg.outputs {
            let txt = match &ro.formula {
                Outcome::Determined(CellFormula::Num(aff)) => {
                    format!(
                        "{} = {} (slope {})",
                        oid,
                        aff.to_formula_string(&atlas.axis),
                        format_human_rational(aff.slope)
                    )
                }
                Outcome::Determined(f) => format!("{} = {}", oid, f.to_formula_string(&atlas.axis)),
                other => format!("{} = {}", oid, other),
            };
            outs_summary.push(txt);
        }
        let summary_joined = outs_summary.join(" | ");
        let branches: Vec<&str> = reg.active_branches.iter().map(|s| s.as_str()).collect();
        let cites: Vec<&str> = reg.citations.iter().map(|s| s.as_str()).collect();

        let _ = writeln!(rows_html,
            "<tr class=\"regime-row\" data-idx=\"{}\"><td><span class=\"swatch\" style=\"background:{}\"></span>R{}</td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>",
            i,
            color,
            reg.index,
            html_escape(&reg.interval.to_notation()),
            html_escape(&summary_joined),
            html_escape(&branches.join(", "))
        );

        if i > 0 {
            detail_data.push(',');
        }
        let _ = write!(detail_data,
            "{{\"index\":{},\"interval\":\"{}\",\"outputs\":\"{}\",\"branches\":\"{}\",\"citations\":\"{}\"}}",
            reg.index,
            json_escape(&reg.interval.to_notation()),
            json_escape(&summary_joined),
            json_escape(&branches.join(", ")),
            json_escape(&cites.join("; "))
        );
    }
    detail_data.push(']');

    let mut boundary_markers = String::new();
    for b in &atlas.boundaries {
        let bx = project_x(b.at, atlas.lo, span, 84, 776);
        let stroke = match b.kind {
            BoundaryKind::Cliff => "#ef4444",
            BoundaryKind::LabelFlip => "#f59e0b",
            BoundaryKind::StatusChange => "#a855f7",
            _ => "#94a3b8",
        };
        let label = format!("{} @ {}", b.kind.as_str(), format_human_rational(b.at));
        let _ = writeln!(boundary_markers,
            "<line x1=\"{}\" y1=\"14\" x2=\"{}\" y2=\"92\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"4,3\"><title>{}</title></line>",
            bx, bx, stroke, html_escape(&label)
        );
    }

    let mut opt_overlay = String::new();
    let mut opt_banner = String::new();
    if let Some(o) = opt {
        if let Some(best) = &o.best {
            let ox = project_x(best.optimal_at, atlas.lo, span, 84, 776);
            let _ = writeln!(opt_overlay,
                "<circle cx=\"{}\" cy=\"53\" r=\"7\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.2\"><title>Optimum: {}={} => {}={}</title></circle>",
                ox,
                html_escape(&o.axis),
                html_escape(&format_human_rational(best.optimal_at)),
                html_escape(&o.objective),
                html_escape(&format_human_rational(best.objective_value)),
            );
            opt_banner = format!(
                "<div class=\"banner\"><strong>Exact Optimum ({} {}):</strong> <code>{} = {}</code> &rarr; <code>{} = {}</code> (Regime #{}, attained: {})</div>",
                html_escape(o.direction.as_str()),
                html_escape(&o.objective),
                html_escape(&o.axis),
                html_escape(&format_human_rational(best.optimal_at)),
                html_escape(&o.objective),
                html_escape(&format_human_rational(best.objective_value)),
                best.regime_index,
                best.attained,
            );
        }
    }

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Graphula Regime Explorer — {title}</title>
<style>
  :root {{ --bg:#0b1120; --panel:#111827; --border:#1f2937; --fg:#f1f5f9; --muted:#94a3b8; --accent:#38bdf8; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:24px; font-family:ui-sans-serif,system-ui,-apple-system,sans-serif; background:var(--bg); color:var(--fg); }}
  h1 {{ margin:0 0 6px; font-size:1.35rem; }}
  .sub {{ color:var(--muted); margin:0 0 16px; font-size:0.9rem; }}
  .card {{ background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:16px; margin-bottom:14px; }}
  .card-title {{ font-size:0.86rem; color:var(--muted); margin-bottom:8px; text-transform:uppercase; letter-spacing:0.04em; }}
  .banner {{ background:#064e3b; border:1px solid #10b981; border-radius:8px; padding:10px 14px; margin-bottom:14px; font-size:0.92rem; }}
  svg {{ width:100%; height:auto; display:block; background:#020617; border-radius:8px; }}
  .regime-cell, .curve-seg {{ cursor:pointer; transition:opacity 120ms, stroke-width 120ms; }}
  .regime-cell:hover, .regime-cell.active {{ fill-opacity:1; stroke:#f8fafc; stroke-width:2.5; }}
  .curve-seg:hover, .curve-seg.active {{ stroke-width:6; }}
  #inspector {{ font-size:0.9rem; line-height:1.5; }}
  table {{ width:100%; border-collapse:collapse; font-size:0.86rem; }}
  th, td {{ text-align:left; padding:8px 10px; border-bottom:1px solid var(--border); vertical-align:top; }}
  tr.regime-row:hover, tr.regime-row.active {{ background:#1e293b; cursor:pointer; }}
  .swatch {{ display:inline-block; width:10px; height:10px; border-radius:2px; margin-right:6px; }}
  code {{ font-family:ui-monospace,SFMono-Regular,Menlo,monospace; color:var(--accent); }}
</style>
</head>
<body>
  <h1>Graphula 1D Regime Explorer — {title}</h1>
  <p class="sub">Axis: <code>{axis}</code> in <code>[{lo}, {hi}]</code> &middot; {n_reg} exact regimes &middot; {n_bnd} boundaries &middot; zero floating point</p>
  {opt_banner}
  {curve_svg_section}
  <div class="card">
    <div class="card-title">Exact Regime Partition Strip</div>
    <svg viewBox="0 0 900 112" role="img" aria-label="1D Regime Partition">
      {svg_rects}
      {boundary_markers}
      {opt_overlay}
      <text x="84" y="106" fill="#94a3b8" font-size="11" font-family="monospace">{lo}</text>
      <text x="860" y="106" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{hi}</text>
    </svg>
  </div>
  <div class="card" id="inspector">Click or hover any curve segment or regime cell to inspect its exact rational formulas, branches, and citations.</div>
  <div class="card">
    <table>
      <thead><tr><th>Regime</th><th>Interval</th><th>Exact Formulas</th><th>Active Branches</th></tr></thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
{js_esc}
const REGIMES = {detail_data};
function selectRegime(idx) {{
  document.querySelectorAll('.regime-cell, .curve-seg, .regime-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const r = REGIMES[idx];
  if (!r) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Regime #' + esc(r.index) + '</strong> &middot; <code>' + esc(r.interval) + '</code><br/>' +
    '<strong>Formulas:</strong> ' + esc(r.outputs) + '<br/>' +
    '<strong>Active branches:</strong> ' + esc(r.branches || 'none') + '<br/>' +
    '<strong>Citations:</strong> ' + esc(r.citations || 'none');
}}
document.querySelectorAll('.regime-cell, .curve-seg, .regime-row').forEach(el => {{
  el.addEventListener('click', () => selectRegime(Number(el.dataset.idx)));
  el.addEventListener('mouseenter', () => selectRegime(Number(el.dataset.idx)));
}});
if (REGIMES.length > 0) selectRegime(0);
</script>
</body>
</html>
"##,
        title = html_escape(&atlas.graph_id),
        axis = html_escape(&atlas.axis),
        lo = html_escape(&format_tick(atlas.lo)),
        hi = html_escape(&format_tick(atlas.hi)),
        n_reg = atlas.regimes.len(),
        n_bnd = atlas.boundaries.len(),
        opt_banner = opt_banner,
        curve_svg_section = curve_svg_section,
        svg_rects = svg_rects,
        boundary_markers = boundary_markers,
        opt_overlay = opt_overlay,
        rows_html = rows_html,
        detail_data = detail_data,
        js_esc = JS_HTML_ESCAPE,
    )
}

/// Generates a zero-dependency, self-contained interactive HTML + SVG explorer for a 2D
/// exact convex-polygon regime atlas (optionally overlaying a 2D optimization optimum and/or
/// a 2D weighted-L1 counterfactual perturbation arrow).
pub fn render_atlas_2d_html(
    atlas: &Atlas2D,
    opt: Option<&OptimizeReport2D>,
    flip: Option<&FlipReport2D>,
) -> String {
    let x_span = atlas.x_hi.checked_sub(atlas.x_lo).unwrap_or(Rational::ONE);
    let y_span = atlas.y_hi.checked_sub(atlas.y_lo).unwrap_or(Rational::ONE);

    let mut svg_polys = String::new();
    let mut rows_html = String::new();
    let mut detail_data = String::from("[");

    for (i, reg) in atlas.regimes.iter().enumerate() {
        let pts: Vec<String> = reg
            .polygon
            .vertices
            .iter()
            .map(|v| {
                let px = project_x(v.x, atlas.x_lo, x_span, 74, 746);
                let py = project_y_inv(v.y, atlas.y_lo, y_span, 440, 400);
                format!("{},{}", px, py)
            })
            .collect();
        let color = palette(i);
        let wx = project_x(reg.witness.x, atlas.x_lo, x_span, 74, 746);
        let wy = project_y_inv(reg.witness.y, atlas.y_lo, y_span, 440, 400);

        let _ = writeln!(svg_polys,
            "<polygon class=\"regime-cell\" data-idx=\"{}\" points=\"{}\" fill=\"{}\" fill-opacity=\"0.72\" stroke=\"#0f172a\" stroke-width=\"1.8\"/>",
            i,
            pts.join(" "),
            color
        );
        let _ = writeln!(svg_polys,
            "<text x=\"{}\" y=\"{}\" fill=\"#f8fafc\" font-size=\"11\" font-family=\"monospace\" text-anchor=\"middle\" pointer-events=\"none\">R{}</text>",
            wx, wy, reg.index
        );

        let mut outs = Vec::new();
        for (oid, ro) in &reg.outputs {
            let txt = match &ro.formula {
                Outcome::Determined(CellFormula2D::Num(aff)) => {
                    format!(
                        "{} = {}",
                        oid,
                        aff.to_formula_string(&atlas.axis_x, &atlas.axis_y)
                    )
                }
                Outcome::Determined(f) => {
                    format!(
                        "{} = {}",
                        oid,
                        f.to_formula_string(&atlas.axis_x, &atlas.axis_y)
                    )
                }
                other => format!("{} = {}", oid, other.status_tag()),
            };
            outs.push(txt);
        }
        let summary = outs.join(" | ");
        let pct = reg
            .area_fraction
            .checked_mul(Rational::from_int(100))
            .map(|p| p.to_fixed_decimal(2))
            .unwrap_or_else(|_| reg.area_fraction.to_exact_string());
        let branches: Vec<&str> = reg.active_branches.iter().map(|s| s.as_str()).collect();
        let cites: Vec<&str> = reg.citations.iter().map(|s| s.as_str()).collect();

        let _ = writeln!(rows_html,
            "<tr class=\"regime-row\" data-idx=\"{}\"><td><span class=\"swatch\" style=\"background:{}\"></span>R{}</td><td>{}%</td><td><code>({}, {})</code></td><td>{}</td></tr>",
            i,
            color,
            reg.index,
            html_escape(&pct),
            html_escape(&format_tick(reg.witness.x)),
            html_escape(&format_tick(reg.witness.y)),
            html_escape(&summary)
        );

        if i > 0 {
            detail_data.push(',');
        }
        let _ = write!(detail_data,
            "{{\"index\":{},\"area_pct\":\"{}%\",\"witness\":\"({}, {})\",\"outputs\":\"{}\",\"branches\":\"{}\",\"citations\":\"{}\"}}",
            reg.index,
            json_escape(&pct),
            json_escape(&format_human_rational(reg.witness.x)),
            json_escape(&format_human_rational(reg.witness.y)),
            json_escape(&summary),
            json_escape(&branches.join(", ")),
            json_escape(&cites.join("; "))
        );
    }
    detail_data.push(']');

    let mut overlay_svg = String::new();
    let mut banners = String::new();

    if let Some(o) = opt {
        if let Some(best) = &o.best {
            let ox = project_x(best.optimal_at.x, atlas.x_lo, x_span, 74, 746);
            let oy = project_y_inv(best.optimal_at.y, atlas.y_lo, y_span, 440, 400);
            let _ = writeln!(overlay_svg,
                "<circle cx=\"{}\" cy=\"{}\" r=\"8\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.5\"><title>Optimum: ({}, {}) => {}</title></circle>",
                ox,
                oy,
                html_escape(&format_human_rational(best.optimal_at.x)),
                html_escape(&format_human_rational(best.optimal_at.y)),
                html_escape(&format_human_rational(best.objective_value))
            );
            let _ = write!(banners,
                "<div class=\"banner\"><strong>Exact 2D Optimum ({} {}):</strong> <code>({}={}, {}={})</code> &rarr; <code>{} = {}</code> (Regime #{}, attained: {})</div>",
                html_escape(o.direction.as_str()),
                html_escape(&o.objective),
                html_escape(&o.axis_x),
                html_escape(&format_human_rational(best.optimal_at.x)),
                html_escape(&o.axis_y),
                html_escape(&format_human_rational(best.optimal_at.y)),
                html_escape(&o.objective),
                html_escape(&format_human_rational(best.objective_value)),
                best.regime_index,
                best.attained,
            );
        }
    }

    if let Some(fl) = flip {
        if let Some(best) = &fl.best {
            let sx = project_x(fl.start_at.x, atlas.x_lo, x_span, 74, 746);
            let sy = project_y_inv(fl.start_at.y, atlas.y_lo, y_span, 440, 400);
            let tx = project_x(best.target_at.x, atlas.x_lo, x_span, 74, 746);
            let ty = project_y_inv(best.target_at.y, atlas.y_lo, y_span, 440, 400);
            let _ = write!(overlay_svg,
                "<line x1=\"{sx}\" y1=\"{sy}\" x2=\"{tx}\" y2=\"{ty}\" stroke=\"#facc15\" stroke-width=\"3\" stroke-dasharray=\"6,3\" marker-end=\"url(#arrow)\"/>\n\
                 <circle cx=\"{sx}\" cy=\"{sy}\" r=\"7\" fill=\"#ef4444\" stroke=\"#ffffff\" stroke-width=\"2\"><title>Start ({x0}, {y0})</title></circle>\n\
                 <circle cx=\"{tx}\" cy=\"{ty}\" r=\"6.5\" fill=\"{tfill}\" stroke=\"#facc15\" stroke-width=\"2.2\"><title>Boundary flip ({x1}, {y1}), L1={d}</title></circle>\n",
                sx = sx,
                sy = sy,
                tx = tx,
                ty = ty,
                tfill = if best.attained { "#22c55e" } else { "#020617" },
                x0 = html_escape(&format_human_rational(fl.start_at.x)),
                y0 = html_escape(&format_human_rational(fl.start_at.y)),
                x1 = html_escape(&format_human_rational(best.target_at.x)),
                y1 = html_escape(&format_human_rational(best.target_at.y)),
                d = html_escape(&format_human_rational(best.weighted_l1_distance)),
            );
            let mut action_note = String::new();
            if let Some(act) = &best.actionable {
                let axp = project_x(act.target_at.x, atlas.x_lo, x_span, 74, 746);
                let ayp = project_y_inv(act.target_at.y, atlas.y_lo, y_span, 440, 400);
                let _ = writeln!(overlay_svg,
                    "<circle cx=\"{axp}\" cy=\"{ayp}\" r=\"7\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.2\"><title>Verified step={st}: ({ax}, {ay})</title></circle>",
                    axp = axp,
                    ayp = ayp,
                    st = html_escape(&act.step.to_exact_string()),
                    ax = html_escape(&format_human_rational(act.target_at.x)),
                    ay = html_escape(&format_human_rational(act.target_at.y)),
                );
                action_note = format!(
                    " &middot; <strong>Verified step ({}):</strong> <code>({}, {})</code> (Δ=<code>({}, {})</code>)",
                    html_escape(&act.step.to_exact_string()),
                    html_escape(&format_human_rational(act.target_at.x)),
                    html_escape(&format_human_rational(act.target_at.y)),
                    html_escape(&format_human_rational(act.delta_x)),
                    html_escape(&format_human_rational(act.delta_y)),
                );
            }
            let _ = write!(banners,
                "<div class=\"banner flip-banner\"><strong>Exact 2D Counterfactual Flip:</strong> <code>({}, {})</code> &rarr; <code>({}, {})</code> (Δ=<code>({}, {})</code>, L1=<code>{}</code>, attained: {}){}</div>",
                html_escape(&format_human_rational(fl.start_at.x)),
                html_escape(&format_human_rational(fl.start_at.y)),
                html_escape(&format_human_rational(best.target_at.x)),
                html_escape(&format_human_rational(best.target_at.y)),
                html_escape(&format_human_rational(best.delta_x)),
                html_escape(&format_human_rational(best.delta_y)),
                html_escape(&format_human_rational(best.weighted_l1_distance)),
                best.attained,
                action_note,
            );
        }
    }

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Graphula 2D Regime Explorer — {title}</title>
<style>
  :root {{ --bg:#0b1120; --panel:#111827; --border:#1f2937; --fg:#f1f5f9; --muted:#94a3b8; --accent:#38bdf8; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:24px; font-family:ui-sans-serif,system-ui,-apple-system,sans-serif; background:var(--bg); color:var(--fg); }}
  h1 {{ margin:0 0 6px; font-size:1.35rem; }}
  .sub {{ color:var(--muted); margin:0 0 16px; font-size:0.9rem; }}
  .card {{ background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:16px; margin-bottom:14px; }}
  .banner {{ background:#064e3b; border:1px solid #10b981; border-radius:8px; padding:10px 14px; margin-bottom:12px; font-size:0.9rem; }}
  .flip-banner {{ background:#3b2f0b; border-color:#f59e0b; }}
  svg {{ width:100%; height:auto; display:block; background:#020617; border-radius:8px; }}
  .regime-cell {{ cursor:pointer; transition:opacity 120ms; }}
  .regime-cell:hover, .regime-cell.active {{ fill-opacity:1; stroke:#f8fafc; stroke-width:2.5; }}
  #inspector {{ font-size:0.9rem; line-height:1.5; }}
  table {{ width:100%; border-collapse:collapse; font-size:0.86rem; }}
  th, td {{ text-align:left; padding:8px 10px; border-bottom:1px solid var(--border); vertical-align:top; }}
  tr.regime-row:hover, tr.regime-row.active {{ background:#1e293b; cursor:pointer; }}
  .swatch {{ display:inline-block; width:10px; height:10px; border-radius:2px; margin-right:6px; }}
  code {{ font-family:ui-monospace,SFMono-Regular,Menlo,monospace; color:var(--accent); }}
</style>
</head>
<body>
  <h1>Graphula 2D Convex-Polygon Explorer — {title}</h1>
  <p class="sub"><code>{ax}</code> in <code>[{xlo}, {xhi}]</code> &times; <code>{ay}</code> in <code>[{ylo}, {yhi}]</code> &middot; {n_reg} exact convex polygons &middot; {n_adj} shared edges</p>
  {banners}
  <div class="card">
    <svg viewBox="0 0 860 490" role="img" aria-label="2D Convex Polygon Partition">
      <defs>
        <marker id="arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
          <path d="M 0 1 L 10 5 L 0 9 z" fill="#facc15"/>
        </marker>
      </defs>
      {svg_polys}
      {overlay_svg}
      <text x="74" y="468" fill="#94a3b8" font-size="11" font-family="monospace">{ax}: {xlo}</text>
      <text x="820" y="468" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{xhi}</text>
      <text x="66" y="48" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{yhi}</text>
      <text x="66" y="442" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{ylo}</text>
      <text x="14" y="240" fill="#94a3b8" font-size="11" font-family="monospace" transform="rotate(-90 14 240)" text-anchor="middle">{ay}</text>
    </svg>
  </div>
  <div class="card" id="inspector">Click or hover any 2D polygon to inspect its exact rational affine formulas, witness point, and citations.</div>
  <div class="card">
    <table>
      <thead><tr><th>Regime</th><th>Area</th><th>Witness</th><th>Exact Formulas</th></tr></thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
{js_esc}
const REGIMES = {detail_data};
function selectRegime(idx) {{
  document.querySelectorAll('.regime-cell, .regime-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const r = REGIMES[idx];
  if (!r) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Regime #' + esc(r.index) + '</strong> (' + esc(r.area_pct) + ' of domain) &middot; witness <code>' + esc(r.witness) + '</code><br/>' +
    '<strong>Formulas:</strong> ' + esc(r.outputs) + '<br/>' +
    '<strong>Active branches:</strong> ' + esc(r.branches || 'none') + '<br/>' +
    '<strong>Citations:</strong> ' + esc(r.citations || 'none');
}}
document.querySelectorAll('.regime-cell, .regime-row').forEach(el => {{
  el.addEventListener('click', () => selectRegime(Number(el.dataset.idx)));
  el.addEventListener('mouseenter', () => selectRegime(Number(el.dataset.idx)));
}});
if (REGIMES.length > 0) selectRegime(0);
</script>
</body>
</html>
"##,
        title = html_escape(&atlas.graph_id),
        ax = html_escape(&atlas.axis_x),
        ay = html_escape(&atlas.axis_y),
        xlo = html_escape(&format_tick(atlas.x_lo)),
        xhi = html_escape(&format_tick(atlas.x_hi)),
        ylo = html_escape(&format_tick(atlas.y_lo)),
        yhi = html_escape(&format_tick(atlas.y_hi)),
        n_reg = atlas.regimes.len(),
        n_adj = atlas.adjacencies.len(),
        banners = banners,
        svg_polys = svg_polys,
        overlay_svg = overlay_svg,
        rows_html = rows_html,
        detail_data = detail_data,
        js_esc = JS_HTML_ESCAPE,
    )
}

fn format_opt_pct(v: Option<Rational>) -> String {
    match v {
        Some(r) => format_pct(r),
        None => "n/a".to_string(),
    }
}

/// Renders a zero-CDN interactive HTML+SVG exact step-curve chart for 1D continuous tuning
/// (`Precision`, `Recall`, `FPR` across exact rational threshold intervals).
pub fn render_tune_html(report: &TuneReport) -> String {
    let span = report
        .hi
        .checked_sub(report.lo)
        .unwrap_or(Rational::from_int(1));
    let px_lo: i128 = 84;
    let px_span: i128 = 776;
    let py_top: i128 = 36;
    let py_bottom: i128 = 256;
    let py_height: i128 = py_bottom - py_top;

    let mut grid_svg = String::new();
    for step_idx in 0..=4i128 {
        let frac = Rational::new(step_idx, 4).unwrap_or(Rational::ZERO);
        let y_px = project_y_inv(frac, Rational::ZERO, Rational::ONE, py_bottom, py_height);
        let pct_lbl = format!("{}%", step_idx * 25);
        let _ = write!(
            grid_svg,
            r##"<line x1="{px_lo}" y1="{y}" x2="{px_hi}" y2="{y}" stroke="#1e293b" stroke-width="1"/>"##,
            px_lo = px_lo,
            px_hi = px_lo + px_span,
            y = y_px,
        );
        let _ = write!(
            grid_svg,
            r##"<text x="{tx}" y="{y}" dy="4" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{lbl}</text>"##,
            tx = px_lo - 8,
            y = y_px,
            lbl = pct_lbl,
        );
    }

    let mut best_band_svg = String::new();
    if let Some(best) = &report.best {
        let x1 = project_x(best.interval.lo, report.lo, span, px_lo, px_span);
        let w_rat = best
            .interval
            .hi
            .checked_sub(best.interval.lo)
            .and_then(|d| {
                if span.is_zero() {
                    Ok(Rational::ZERO)
                } else {
                    d.checked_div(span)
                }
            })
            .and_then(|r| r.checked_mul(Rational::from_int(px_span)))
            .unwrap_or(Rational::ZERO);
        let w_px = if w_rat < Rational::from_int(4) {
            "4.00".to_string()
        } else {
            w_rat.to_fixed_decimal(2)
        };
        let wx = project_x(best.witness, report.lo, span, px_lo, px_span);
        let _ = write!(
            best_band_svg,
            r##"<rect x="{x1}" y="{py_top}" width="{w}" height="{py_height}" fill="#22c55e" fill-opacity="0.16" stroke="#22c55e" stroke-width="1.2" stroke-dasharray="4,3"/>"##,
            x1 = x1,
            py_top = py_top,
            w = w_px,
            py_height = py_height,
        );
        let _ = write!(
            best_band_svg,
            r##"<line x1="{wx}" y1="{py_top}" x2="{wx}" y2="{py_bottom}" stroke="#22c55e" stroke-width="2" stroke-dasharray="4,2"/>"##,
            wx = wx,
            py_top = py_top,
            py_bottom = py_bottom,
        );
        let _ = write!(
            best_band_svg,
            r##"<text x="{wx}" y="22" fill="#86efac" font-size="11" font-family="monospace" font-weight="600" text-anchor="middle">Optimal witness = {wlbl}</text>"##,
            wx = wx,
            wlbl = html_escape(&format_human_rational(best.witness)),
        );
    }

    let mut constraint_svg = String::new();
    if let Some(cap) = report.constraints.max_fpr {
        let cy = project_y_inv(cap, Rational::ZERO, Rational::ONE, py_bottom, py_height);
        let _ = write!(
            constraint_svg,
            r##"<line x1="{px_lo}" y1="{cy}" x2="{px_hi}" y2="{cy}" stroke="#f87171" stroke-width="1.5" stroke-dasharray="6,4"/>"##,
            px_lo = px_lo,
            px_hi = px_lo + px_span,
            cy = cy,
        );
        let _ = write!(
            constraint_svg,
            r##"<text x="{tx}" y="{cy}" dy="-4" fill="#fca5a5" font-size="10" font-family="monospace" text-anchor="end">max FPR = {lbl}</text>"##,
            tx = px_lo + px_span - 4,
            cy = cy,
            lbl = html_escape(&format_pct(cap)),
        );
    }

    let mut series_svg = String::new();
    let mut hit_rects_svg = String::new();
    let mut rows_html = String::new();
    let mut detail_json_items: Vec<String> = Vec::new();

    for iv in &report.intervals {
        let x1 = project_x(iv.interval.lo, report.lo, span, px_lo, px_span);
        let x2 = project_x(iv.interval.hi, report.lo, span, px_lo, px_span);
        let w_rat = iv
            .width
            .checked_div(if span.is_zero() { Rational::ONE } else { span })
            .and_then(|r| r.checked_mul(Rational::from_int(px_span)))
            .unwrap_or(Rational::ZERO);
        let w_str = if w_rat < Rational::from_int(2) {
            "2.00".to_string()
        } else {
            w_rat.to_fixed_decimal(2)
        };

        let _ = write!(
            hit_rects_svg,
            r##"<rect class="regime-cell" data-idx="{idx}" x="{x1}" y="{py_top}" width="{w}" height="{py_height}" fill="transparent" stroke="transparent"/>"##,
            idx = iv.index,
            x1 = x1,
            py_top = py_top,
            w = w_str,
            py_height = py_height,
        );

        let draw_step = |val_opt: Option<Rational>, color: &str, name: &str, out: &mut String| {
            if let Some(v) = val_opt {
                let y = project_y_inv(v, Rational::ZERO, Rational::ONE, py_bottom, py_height);
                if iv.interval.is_point() {
                    let _ = write!(
                        out,
                        r##"<circle cx="{x1}" cy="{y}" r="3.5" fill="{color}"><title>{name}: {pct} at {iv}</title></circle>"##,
                        x1 = x1,
                        y = y,
                        color = color,
                        name = name,
                        pct = html_escape(&format_pct(v)),
                        iv = html_escape(&iv.interval.to_notation()),
                    );
                } else {
                    let _ = write!(
                        out,
                        r##"<line x1="{x1}" y1="{y}" x2="{x2}" y2="{y}" stroke="{color}" stroke-width="3" stroke-linecap="round"><title>{name}: {pct} on {iv}</title></line>"##,
                        x1 = x1,
                        x2 = x2,
                        y = y,
                        color = color,
                        name = name,
                        pct = html_escape(&format_pct(v)),
                        iv = html_escape(&iv.interval.to_notation()),
                    );
                }
            }
        };

        draw_step(iv.recall, "#22c55e", "Recall", &mut series_svg);
        draw_step(iv.precision, "#3b82f6", "Precision", &mut series_svg);
        draw_step(iv.fpr, "#ef4444", "FPR", &mut series_svg);

        let is_best = report
            .best
            .as_ref()
            .map(|b| b.index == iv.index)
            .unwrap_or(false);
        let tag = if is_best {
            " <span style=\"color:#86efac;font-weight:700\">★ OPTIMAL</span>"
        } else if !iv.feasible {
            " <span style=\"color:#fca5a5\">(infeasible)</span>"
        } else {
            ""
        };

        let _ = write!(
            rows_html,
            r##"<tr class="regime-row" data-idx="{idx}"><td>#{idx} <code>{iv}</code>{tag}</td><td><code>{wit}</code></td><td>TP={tp} FP={fp} TN={tn} FN={fn_c}</td><td>{prec}</td><td>{rec}</td><td>{fpr}</td><td>{f1}</td></tr>"##,
            idx = iv.index,
            iv = html_escape(&iv.interval.to_notation()),
            tag = tag,
            wit = html_escape(&format_human_rational(iv.witness)),
            tp = iv.tp,
            fp = iv.fp,
            tn = iv.tn,
            fn_c = iv.fn_count,
            prec = html_escape(&format_opt_pct(iv.precision)),
            rec = html_escape(&format_opt_pct(iv.recall)),
            fpr = html_escape(&format_opt_pct(iv.fpr)),
            f1 = html_escape(&format_opt_pct(iv.f1)),
        );

        detail_json_items.push(format!(
            "{{\"index\":{},\"interval\":\"{}\",\"witness\":\"{}\",\"width\":\"{}\",\"counts\":\"TP={} FP={} TN={} FN={}\",\"metrics\":\"Precision={} | Recall={} | FPR={} | F1={}\",\"left_flips\":\"{}\",\"right_flips\":\"{}\",\"feasible\":{}}}",
            iv.index,
            json_escape(&iv.interval.to_notation()),
            json_escape(&format_human_rational(iv.witness)),
            json_escape(&format_human_rational(iv.width)),
            iv.tp,
            iv.fp,
            iv.tn,
            iv.fn_count,
            json_escape(&format_opt_pct(iv.precision)),
            json_escape(&format_opt_pct(iv.recall)),
            json_escape(&format_opt_pct(iv.fpr)),
            json_escape(&format_opt_pct(iv.f1)),
            json_escape(&iv.left_flip_ids.join(", ")),
            json_escape(&iv.right_flip_ids.join(", ")),
            iv.feasible
        ));
    }

    let best_banner = match &report.best {
        Some(b) => format!(
            r##"<div class="banner"><strong>Exact Optimal Interval ({obj}):</strong> <code>{axis} ∈ {iv}</code> &rarr; witness <code>{wit}</code> (safety width <code>{w}</code>, box margin <code>{m}</code>) &middot; TP={tp} FP={fp} TN={tn} FN={fn_c} &middot; Precision={prec}, Recall={rec}, FPR={fpr}, F1={f1}</div>"##,
            obj = html_escape(report.objective.as_str()),
            axis = html_escape(&report.axis),
            iv = html_escape(&b.interval.to_notation()),
            wit = html_escape(&format_human_rational(b.witness)),
            w = html_escape(&format_human_rational(b.width)),
            m = html_escape(&crate::calibrate::format_pct(b.margin)),
            tp = b.tp,
            fp = b.fp,
            tn = b.tn,
            fn_c = b.fn_count,
            prec = html_escape(&format_opt_pct(b.precision)),
            rec = html_escape(&format_opt_pct(b.recall)),
            fpr = html_escape(&format_opt_pct(b.fpr)),
            f1 = html_escape(&format_opt_pct(b.f1)),
        ),
        None => r##"<div class="banner" style="background:#3b0f16;border-color:#7f1d1d;color:#fecaca"><strong>No feasible interval</strong> satisfies the requested constraints across this range.</div>"##.to_string(),
    };

    let detail_data = format!("[{}]", detail_json_items.join(","));

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Graphula Exact Tuning — {title} ({axis})</title>
<style>
  body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; margin: 0; padding: 24px; background: #0f172a; color: #e2e8f0; }}
  h1 {{ margin: 0 0 6px; font-size: 20px; }}
  .meta {{ color: #94a3b8; font-size: 13px; margin-bottom: 16px; }}
  .banner {{ background: #052e16; border: 1px solid #166534; color: #bbf7d0; padding: 10px 14px; border-radius: 8px; margin-bottom: 16px; font-size: 13px; }}
  .card {{ background: #1e293b; border: 1px solid #334155; border-radius: 10px; padding: 16px; margin-bottom: 16px; }}
  .legend {{ display: flex; gap: 18px; font-size: 12px; color: #cbd5e1; margin-bottom: 10px; }}
  .dot {{ display: inline-block; width: 10px; height: 10px; border-radius: 999px; margin-right: 6px; }}
  svg {{ width: 100%; height: auto; display: block; }}
  .regime-cell {{ cursor: pointer; }}
  .regime-cell:hover, .regime-cell.active {{ fill: rgba(56, 189, 248, 0.12); }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid #334155; }}
  th {{ color: #94a3b8; font-weight: 600; }}
  .regime-row {{ cursor: pointer; }}
  .regime-row:hover, .regime-row.active {{ background: #334155; }}
  code {{ color: #38bdf8; font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }}
  #inspector {{ font-size: 13px; line-height: 1.5; }}
</style>
</head>
<body>
  <h1>Graphula Exact Parameter Tuning: {title}</h1>
  <div class="meta">Sweeping <code>{axis}</code> ∈ [{lo}, {hi}] for <code>{output} == "{pos}"</code> &middot; {n_rec} labeled records &middot; {n_iv} exact constant-confusion intervals</div>
  {best_banner}
  <div class="card">
    <div class="legend">
      <span><i class="dot" style="background:#22c55e"></i>Recall</span>
      <span><i class="dot" style="background:#3b82f6"></i>Precision</span>
      <span><i class="dot" style="background:#ef4444"></i>False Positive Rate (FPR)</span>
    </div>
    <svg viewBox="0 0 900 290" role="img" aria-label="Exact Continuous Tuning Step Curves">
      {grid_svg}
      {best_band_svg}
      <line x1="84" y1="36" x2="84" y2="256" stroke="#475569" stroke-width="1.2"/>
      <line x1="84" y1="256" x2="860" y2="256" stroke="#475569" stroke-width="1.2"/>
      {constraint_svg}
      {series_svg}
      {hit_rects_svg}
      <text x="84" y="276" fill="#94a3b8" font-size="11" font-family="monospace">{axis}: {lo}</text>
      <text x="860" y="276" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{hi}</text>
    </svg>
  </div>
  <div class="card" id="inspector">Hover or click any threshold interval to inspect exact counts and which labeled records flip on its left/right edges.</div>
  <div class="card">
    <table>
      <thead><tr><th>Exact Interval</th><th>Witness</th><th>Counts</th><th>Precision</th><th>Recall</th><th>FPR</th><th>F1</th></tr></thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
{js_esc}
const INTERVALS = {detail_data};
function selectInterval(idx) {{
  document.querySelectorAll('.regime-cell, .regime-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const r = INTERVALS[idx];
  if (!r) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Interval #' + esc(r.index) + '</strong> <code>' + esc(r.interval) + '</code> (width <code>' + esc(r.width) + '</code>, witness <code>' + esc(r.witness) + '</code>)<br/>' +
    '<strong>Counts:</strong> ' + esc(r.counts) + ' &middot; ' + esc(r.metrics) + '<br/>' +
    '<strong>Flips on left boundary:</strong> ' + esc(r.left_flips || 'none') + ' &middot; <strong>Flips on right boundary:</strong> ' + esc(r.right_flips || 'none');
}}
document.querySelectorAll('.regime-cell, .regime-row').forEach(el => {{
  el.addEventListener('click', () => selectInterval(Number(el.dataset.idx)));
  el.addEventListener('mouseenter', () => selectInterval(Number(el.dataset.idx)));
}});
if (INTERVALS.length > 0) selectInterval(0);
</script>
</body>
</html>
"##,
        title = html_escape(&report.graph_id),
        axis = html_escape(&report.axis),
        lo = html_escape(&format_tick(report.lo)),
        hi = html_escape(&format_tick(report.hi)),
        output = html_escape(&report.output),
        pos = html_escape(&report.positive_label),
        n_rec = report.evaluated_records,
        n_iv = report.intervals.len(),
        best_banner = best_banner,
        grid_svg = grid_svg,
        best_band_svg = best_band_svg,
        constraint_svg = constraint_svg,
        series_svg = series_svg,
        hit_rects_svg = hit_rects_svg,
        rows_html = rows_html,
        detail_data = detail_data,
        js_esc = JS_HTML_ESCAPE,
    )
}

fn tune_2d_cell_style(cell: &TuneCell2D, feasible: bool) -> (&'static str, &'static str) {
    if !feasible {
        return ("#7f1d1d", "0.58");
    }
    let c95 = Rational::new(95, 100).unwrap_or(Rational::ONE);
    let c85 = Rational::new(85, 100).unwrap_or(Rational::ONE);
    let c70 = Rational::new(70, 100).unwrap_or(Rational::ONE);
    let c50 = Rational::new(50, 100).unwrap_or(Rational::ONE);
    match cell.f1 {
        Some(v) if v >= c95 => ("#10b981", "0.86"),
        Some(v) if v >= c85 => ("#06b6d4", "0.80"),
        Some(v) if v >= c70 => ("#f59e0b", "0.78"),
        Some(v) if v >= c50 => ("#f97316", "0.74"),
        _ => ("#475569", "0.72"),
    }
}

/// Renders a zero-CDN interactive HTML+SVG exact 2D convex-polygon heatmap for joint 2D
/// parameter/weight tuning (`tune_2d`).
pub fn render_tune_2d_html(report: &TuneReport2D) -> String {
    let x_span = report
        .x_hi
        .checked_sub(report.x_lo)
        .unwrap_or(Rational::ONE);
    let y_span = report
        .y_hi
        .checked_sub(report.y_lo)
        .unwrap_or(Rational::ONE);

    let px_lo: i128 = 80;
    let px_span: i128 = 740;
    let py_top: i128 = 40;
    let py_bottom: i128 = 450;
    let py_height: i128 = py_bottom - py_top;

    // Axis ticks (0%, 25%, 50%, 75%, 100%)
    let mut ticks_svg = String::new();
    for step_idx in 0..=4i128 {
        let frac = Rational::new(step_idx, 4).unwrap_or(Rational::ZERO);
        let xv = report
            .x_lo
            .checked_add(x_span.checked_mul(frac).unwrap_or(Rational::ZERO))
            .unwrap_or(report.x_lo);
        let yv = report
            .y_lo
            .checked_add(y_span.checked_mul(frac).unwrap_or(Rational::ZERO))
            .unwrap_or(report.y_lo);
        let px = project_x(xv, report.x_lo, x_span, px_lo, px_span);
        let py = project_y_inv(yv, report.y_lo, y_span, py_bottom, py_height);

        let _ = write!(ticks_svg,
            "<line x1=\"{px}\" y1=\"{py_bottom}\" x2=\"{px}\" y2=\"{tick_y}\" stroke=\"#64748b\" stroke-width=\"1.2\"/>\n\
             <text x=\"{px}\" y=\"{lbl_y}\" fill=\"#94a3b8\" font-size=\"11\" font-family=\"monospace\" text-anchor=\"middle\">{xlbl}</text>\n",
            px = px,
            py_bottom = py_bottom,
            tick_y = py_bottom + 5,
            lbl_y = py_bottom + 18,
            xlbl = html_escape(&format_tick(xv)),
        );
        let _ = write!(ticks_svg,
            "<line x1=\"{tick_x}\" y1=\"{py}\" x2=\"{px_lo}\" y2=\"{py}\" stroke=\"#64748b\" stroke-width=\"1.2\"/>\n\
             <text x=\"{lbl_x}\" y=\"{py}\" dy=\"4\" fill=\"#94a3b8\" font-size=\"11\" font-family=\"monospace\" text-anchor=\"end\">{ylbl}</text>\n",
            tick_x = px_lo - 5,
            px_lo = px_lo,
            py = py,
            lbl_x = px_lo - 10,
            ylbl = html_escape(&format_tick(yv)),
        );
    }

    // Effective region-level feasibility per listed cell (includes --min-margin disqualification).
    let mut cell_feasible_map: std::collections::BTreeMap<usize, bool> =
        std::collections::BTreeMap::new();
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

    let best_idx = report.best.as_ref().map(|b| b.index);
    // The cells of the region the optimum lies in. Empty when the cells are not listed.
    let best_region_cells: Vec<usize> = report
        .best_region
        .as_ref()
        .map(|r| r.cells.clone())
        .unwrap_or_default();
    let mut svg_polys = String::new();
    let mut svg_plateau_overlays = String::new();
    let mut svg_best_overlay = String::new();
    let mut detail_json_items: Vec<String> = Vec::with_capacity(report.cells.len());

    let min_label_frac = Rational::new(3, 100).unwrap_or(Rational::ZERO);

    for cell in &report.cells {
        let pts: Vec<String> = cell
            .polygon
            .vertices
            .iter()
            .map(|v| {
                let px = project_x(v.x, report.x_lo, x_span, px_lo, px_span);
                let py = project_y_inv(v.y, report.y_lo, y_span, py_bottom, py_height);
                format!("{},{}", px, py)
            })
            .collect();
        let pts_str = pts.join(" ");
        let is_feasible = effective_feasible(cell);
        let (fill, opacity) = tune_2d_cell_style(cell, is_feasible);
        let is_best = best_idx == Some(cell.index);
        let in_best_region = !is_best && best_region_cells.contains(&cell.index);
        let is_co_optimal = !is_best
            && is_feasible
            && report
                .best
                .as_ref()
                .map(|b| compare_objective_2d(cell, b, report.objective) == Ordering::Equal)
                .unwrap_or(false);

        let wx = project_x(cell.witness.x, report.x_lo, x_span, px_lo, px_span);
        let wy = project_y_inv(cell.witness.y, report.y_lo, y_span, py_bottom, py_height);

        let title = format!(
            "Cell #{} | Area {} | F1={} | TP={} FP={} TN={} FN={}",
            cell.index,
            crate::calibrate::format_pct_wide(&cell.area_fraction),
            format_opt_pct(cell.f1),
            cell.tp,
            cell.fp,
            cell.tn,
            cell.fn_count
        );

        let _ = writeln!(svg_polys,
            "<polygon class=\"poly-cell\" data-idx=\"{idx}\" points=\"{pts}\" fill=\"{fill}\" fill-opacity=\"{op}\" stroke=\"#0f172a\" stroke-width=\"1.4\" tabindex=\"0\"><title>{title}</title></polygon>",
            idx = cell.index,
            pts = pts_str,
            fill = fill,
            op = opacity,
            title = html_escape(&title),
        );

        if cell.area_fraction >= min_label_frac {
            let _ = writeln!(svg_polys,
                "<text x=\"{wx}\" y=\"{wy}\" dy=\"4\" fill=\"#f8fafc\" font-size=\"10.5\" font-family=\"monospace\" font-weight=\"600\" text-anchor=\"middle\" pointer-events=\"none\">C{idx}</text>",
                wx = wx,
                wy = wy,
                idx = cell.index,
            );
        }

        if in_best_region {
            // The other cells of the region the optimum lies in: the same answer for every
            // record, cut off from the best cell by a line on which nothing changes.
            let _ = writeln!(svg_plateau_overlays,
                "<polygon points=\"{pts}\" fill=\"none\" stroke=\"#facc15\" stroke-width=\"2\" stroke-linejoin=\"round\" pointer-events=\"none\"/>",
                pts = pts_str,
            );
        }

        if is_co_optimal && !in_best_region {
            let _ = writeln!(svg_plateau_overlays,
                "<polygon points=\"{pts}\" fill=\"none\" stroke=\"#fde047\" stroke-width=\"2\" stroke-dasharray=\"5,3\" pointer-events=\"none\"/>",
                pts = pts_str,
            );
        }

        if is_best {
            let _ = write!(svg_best_overlay,
                "<polygon points=\"{pts}\" fill=\"none\" stroke=\"#facc15\" stroke-width=\"3.2\" stroke-linejoin=\"round\" pointer-events=\"none\"/>\n\
                 <line x1=\"{wx}\" y1=\"{py_top}\" x2=\"{wx}\" y2=\"{py_bottom}\" stroke=\"#facc15\" stroke-width=\"1.2\" stroke-dasharray=\"4,3\" stroke-opacity=\"0.75\" pointer-events=\"none\"/>\n\
                 <line x1=\"{px_lo}\" y1=\"{wy}\" x2=\"{px_hi}\" y2=\"{wy}\" stroke=\"#facc15\" stroke-width=\"1.2\" stroke-dasharray=\"4,3\" stroke-opacity=\"0.75\" pointer-events=\"none\"/>\n\
                 <circle cx=\"{wx}\" cy=\"{wy}\" r=\"6.5\" fill=\"#facc15\" stroke=\"#0f172a\" stroke-width=\"2\" pointer-events=\"none\"/>\n\
                 <circle cx=\"{wx}\" cy=\"{wy}\" r=\"11\" fill=\"none\" stroke=\"#facc15\" stroke-width=\"1.5\" pointer-events=\"none\"/>\n",
                pts = pts_str,
                wx = wx,
                wy = wy,
                py_top = py_top,
                py_bottom = py_bottom,
                px_lo = px_lo,
                px_hi = px_lo + px_span,
            );
            if let Some(region) = &report.best_region {
                if let Some(m_rat) = region.margin.to_rational() {
                    if m_rat.is_positive() {
                        if let (Ok(dx), Ok(dy)) =
                            (m_rat.checked_mul(x_span), m_rat.checked_mul(y_span))
                        {
                            if let (Ok(bx0), Ok(bx1), Ok(by0), Ok(by1)) = (
                                region.witness.x.checked_sub(dx),
                                region.witness.x.checked_add(dx),
                                region.witness.y.checked_sub(dy),
                                region.witness.y.checked_add(dy),
                            ) {
                                let rx0 = project_x(bx0, report.x_lo, x_span, px_lo, px_span);
                                let rx1 = project_x(bx1, report.x_lo, x_span, px_lo, px_span);
                                let ry_top =
                                    project_y_inv(by1, report.y_lo, y_span, py_bottom, py_height);
                                let ry_bot =
                                    project_y_inv(by0, report.y_lo, y_span, py_bottom, py_height);
                                let rw = Rational::parse_exact(&rx1)
                                    .and_then(|a| {
                                        Rational::parse_exact(&rx0).and_then(|b| a.checked_sub(b))
                                    })
                                    .map(|v| v.to_fixed_decimal(2))
                                    .unwrap_or_else(|_| "0".to_string());
                                let rh = Rational::parse_exact(&ry_bot)
                                    .and_then(|a| {
                                        Rational::parse_exact(&ry_top)
                                            .and_then(|b| a.checked_sub(b))
                                    })
                                    .map(|v| v.to_fixed_decimal(2))
                                    .unwrap_or_else(|_| "0".to_string());
                                let mwx = project_x(
                                    region.witness.x,
                                    report.x_lo,
                                    x_span,
                                    px_lo,
                                    px_span,
                                );
                                let mwy = project_y_inv(
                                    region.witness.y,
                                    report.y_lo,
                                    y_span,
                                    py_bottom,
                                    py_height,
                                );
                                let _ = write!(svg_best_overlay,
                                    "<rect x=\"{rx0}\" y=\"{ry_top}\" width=\"{rw}\" height=\"{rh}\" fill=\"#38bdf8\" fill-opacity=\"0.12\" stroke=\"#38bdf8\" stroke-width=\"1.6\" stroke-dasharray=\"4,2\" pointer-events=\"none\"/>\n\
                                     <circle cx=\"{mwx}\" cy=\"{mwy}\" r=\"5\" fill=\"#38bdf8\" stroke=\"#0f172a\" stroke-width=\"1.8\" pointer-events=\"none\"><title>Max-margin witness ({ax}={wx}, {ay}={wy}) | box margin {mpct}</title></circle>\n",
                                    rx0 = rx0,
                                    ry_top = ry_top,
                                    rw = rw,
                                    rh = rh,
                                    mwx = mwx,
                                    mwy = mwy,
                                    ax = html_escape(&report.axis_x),
                                    wx = html_escape(&format_human_rational(region.witness.x)),
                                    ay = html_escape(&report.axis_y),
                                    wy = html_escape(&format_human_rational(region.witness.y)),
                                    mpct = html_escape(&crate::calibrate::format_pct_wide(&region.margin)),
                                );
                            }
                        }
                    }
                }
            }
        }

        let verts_text: Vec<String> = cell
            .polygon
            .vertices
            .iter()
            .map(|v| format!("({}, {})", format_tick(v.x), format_tick(v.y)))
            .collect();
        let status_label = if is_best {
            "★ OPTIMAL"
        } else if is_co_optimal {
            "◆ CO-OPTIMAL"
        } else if is_feasible {
            "FEASIBLE"
        } else {
            "INFEASIBLE"
        };

        let cell_area_human = match cell.area.to_rational() {
            Some(r) => format_human_rational(r),
            None => cell.area.to_exact_string(),
        };
        detail_json_items.push(format!(
            "{{\"index\":{},\"status\":\"{}\",\"area\":\"{}\",\"area_pct\":\"{}\",\"witness\":\"({}, {})\",\"vertices\":\"{}\",\"counts\":\"TP={} FP={} TN={} FN={}\",\"extra_counts\":\"unresolved={}, outsideScope={}\",\"metrics\":\"Precision={} | Recall={} | FPR={} | F1={} | Accuracy={} | Cost={}\",\"feasible\":{}}}",
            cell.index,
            json_escape(status_label),
            json_escape(&cell_area_human),
            json_escape(&crate::calibrate::format_pct_wide(&cell.area_fraction)),
            json_escape(&format_human_rational(cell.witness.x)),
            json_escape(&format_human_rational(cell.witness.y)),
            json_escape(&verts_text.join(" → ")),
            cell.tp,
            cell.fp,
            cell.tn,
            cell.fn_count,
            cell.unresolved,
            cell.outside_scope,
            json_escape(&format_opt_pct(cell.precision)),
            json_escape(&format_opt_pct(cell.recall)),
            json_escape(&format_opt_pct(cell.fpr)),
            json_escape(&format_opt_pct(cell.f1)),
            json_escape(&format_opt_pct(cell.accuracy)),
            json_escape(&format_human_rational(cell.weighted_cost)),
            is_feasible
        ));
    }

    // Sort polygon table rows best-first: the optimal polygon, then the other polygons of its
    // region, then the feasible ones by compare_tune_2d_candidates, then the rest.
    let mut sorted_cells: Vec<&TuneCell2D> = report.cells.iter().collect();
    sorted_cells.sort_by(|a, b| {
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
    for cell in sorted_cells {
        let is_feasible = effective_feasible(cell);
        let (fill, _) = tune_2d_cell_style(cell, is_feasible);
        let is_best = best_idx == Some(cell.index);
        let is_co_optimal = !is_best
            && is_feasible
            && report
                .best
                .as_ref()
                .map(|b| compare_objective_2d(cell, b, report.objective) == Ordering::Equal)
                .unwrap_or(false);
        let badge = if is_best {
            " <span style=\"color:#facc15;font-weight:700\">★ OPTIMAL</span>"
        } else if is_co_optimal {
            " <span style=\"color:#fde047\">◆ plateau</span>"
        } else if !is_feasible {
            " <span style=\"color:#fca5a5\">(infeasible)</span>"
        } else {
            ""
        };
        let _ = writeln!(rows_html,
            "<tr class=\"poly-row\" data-idx=\"{idx}\"><td><span class=\"swatch\" style=\"background:{fill}\"></span>C{idx}{badge}</td><td>{apct}</td><td><code>({wx}, {wy})</code></td><td>TP={tp} FP={fp} TN={tn} FN={fn_c}</td><td>{prec}</td><td>{rec}</td><td>{fpr}</td><td>{f1}</td></tr>",
            idx = cell.index,
            fill = fill,
            badge = badge,
            apct = html_escape(&crate::calibrate::format_pct_wide(&cell.area_fraction)),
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

    let best_banner = match &report.best {
        Some(b) => format!(
            r##"<div class="banner"><strong>Exact 2D Optimal Polygon ({obj}):</strong> Cell <code>#C{idx}</code> &middot; centroid witness <code>({ax}={wx}, {ay}={wy})</code> &middot; cell area <code>{cpct}</code> &middot; {region}full optimal plateau <code>{opct}</code> ({ocnt} polygon{pl}){margin_info} &middot; TP={tp} FP={fp} TN={tn} FN={fn_c} &middot; Precision={prec}, Recall={rec}, FPR={fpr}, F1={f1}</div>"##,
            obj = html_escape(report.objective.as_str()),
            idx = b.index,
            ax = html_escape(&report.axis_x),
            wx = html_escape(&format_human_rational(b.witness.x)),
            ay = html_escape(&report.axis_y),
            wy = html_escape(&format_human_rational(b.witness.y)),
            cpct = html_escape(&crate::calibrate::format_pct_wide(&b.area_fraction)),
            region = match &report.best_region {
                Some(r) => format!(
                    "region <code>#R{}</code> <code>{}</code> in {} polygon{} &middot; ",
                    r.index,
                    html_escape(&crate::calibrate::format_pct_wide(&r.area_fraction)),
                    r.pieces,
                    if r.pieces == 1 { "" } else { "s" }
                ),
                None => String::new(),
            },
            margin_info = match &report.best_region {
                Some(r) => format!(
                    " &middot; max-margin witness <code>({}={},{}{}={})</code> (box margin <code>{}</code>)",
                    html_escape(&report.axis_x),
                    html_escape(&format_human_rational(r.witness.x)),
                    " ",
                    html_escape(&report.axis_y),
                    html_escape(&format_human_rational(r.witness.y)),
                    html_escape(&crate::calibrate::format_pct_wide(&r.margin)),
                ),
                None => String::new(),
            },
            opct = html_escape(&crate::calibrate::format_pct_wide(
                &report.optimal_area_fraction,
            )),
            ocnt = report.optimal_cells_count,
            pl = if report.optimal_cells_count == 1 {
                ""
            } else {
                "s"
            },
            tp = b.tp,
            fp = b.fp,
            tn = b.tn,
            fn_c = b.fn_count,
            prec = html_escape(&format_opt_pct(b.precision)),
            rec = html_escape(&format_opt_pct(b.recall)),
            fpr = html_escape(&format_opt_pct(b.fpr)),
            f1 = html_escape(&format_opt_pct(b.f1)),
        ),
        None => r##"<div class="banner" style="background:#3b0f16;border-color:#7f1d1d;color:#fecaca"><strong>No feasible 2D polygon</strong> satisfies the requested constraints across this parameter plane.</div>"##.to_string(),
    };

    let default_idx = best_idx.unwrap_or(0);
    let detail_data = format!("[{}]", detail_json_items.join(","));

    format!(
        r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width, initial-scale=1"/>
<title>Graphula 2D Joint Tuning Heatmap — {title} ({ax} × {ay})</title>
<style>
  :root {{ --bg:#0b1120; --panel:#111827; --border:#1f2937; --fg:#f1f5f9; --muted:#94a3b8; --accent:#38bdf8; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:24px; font-family:ui-sans-serif,system-ui,-apple-system,sans-serif; background:var(--bg); color:var(--fg); }}
  h1 {{ margin:0 0 6px; font-size:1.35rem; }}
  .meta {{ color:var(--muted); margin:0 0 14px; font-size:0.88rem; }}
  .banner {{ background:#052e16; border:1px solid #10b981; color:#bbf7d0; border-radius:8px; padding:11px 14px; margin-bottom:14px; font-size:0.88rem; line-height:1.45; }}
  .card {{ background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:16px; margin-bottom:14px; }}
  .legend {{ display:flex; flex-wrap:wrap; gap:14px; font-size:0.82rem; color:#cbd5e1; margin-bottom:10px; align-items:center; }}
  .swatch {{ display:inline-block; width:11px; height:11px; border-radius:2px; margin-right:6px; vertical-align:-1px; }}
  svg {{ width:100%; height:auto; display:block; background:#020617; border-radius:8px; }}
  .poly-cell {{ cursor:pointer; transition:fill-opacity 120ms, stroke-width 120ms; }}
  .poly-cell:hover, .poly-cell.active {{ fill-opacity:1; stroke:#f8fafc; stroke-width:2.5; }}
  #inspector {{ font-size:0.88rem; line-height:1.55; }}
  table {{ width:100%; border-collapse:collapse; font-size:0.84rem; }}
  th, td {{ text-align:left; padding:7px 9px; border-bottom:1px solid var(--border); vertical-align:top; }}
  th {{ color:var(--muted); font-weight:600; }}
  tr.poly-row {{ cursor:pointer; }}
  tr.poly-row:hover, tr.poly-row.active {{ background:#1e293b; }}
  code {{ font-family:ui-monospace,SFMono-Regular,Menlo,monospace; color:var(--accent); }}
</style>
</head>
<body>
  <h1>Graphula Exact 2D Joint Tuning Heatmap — {title}</h1>
  <div class="meta"><code>{ax}</code> ∈ [{xlo}, {xhi}] &times; <code>{ay}</code> ∈ [{ylo}, {yhi}] &middot; target <code>{output} == "{pos}"</code> &middot; {n_rec} labeled records &middot; {n_lines} separating lines &rarr; {n_cells} exact convex polygons in {n_regions} region{regions_plural}{listing_note} &middot; zero floating point</div>
  {best_banner}
  <div class="card">
    <div class="legend">
      <span><i class="swatch" style="background:#10b981"></i>F1 &ge; 95%</span>
      <span><i class="swatch" style="background:#06b6d4"></i>F1 85–95%</span>
      <span><i class="swatch" style="background:#f59e0b"></i>F1 70–85%</span>
      <span><i class="swatch" style="background:#f97316"></i>F1 50–70%</span>
      <span><i class="swatch" style="background:#475569"></i>F1 &lt; 50% / n/a</span>
      <span><i class="swatch" style="background:#7f1d1d"></i>Infeasible</span>
      <span><i class="swatch" style="background:transparent;border:2px solid #facc15"></i>Best polygon + centroid witness</span>
    </div>
    <svg viewBox="0 0 880 510" role="img" aria-label="Exact 2D Joint Parameter Tuning Heatmap">
      <rect x="80" y="40" width="740" height="410" fill="#020617" stroke="#334155" stroke-width="1.2"/>
      {svg_polys}
      {svg_plateau_overlays}
      {svg_best_overlay}
      {ticks_svg}
      <text x="450" y="494" fill="#cbd5e1" font-size="12" font-family="monospace" text-anchor="middle">{ax}</text>
      <text x="18" y="245" fill="#cbd5e1" font-size="12" font-family="monospace" transform="rotate(-90 18 245)" text-anchor="middle">{ay}</text>
    </svg>
  </div>
  <div class="card" id="inspector">Hover or click any convex polygon or table row to inspect exact area, centroid witness, vertices, and confusion counts.</div>
  <div class="card">
    <table>
      <thead><tr><th>Polygon</th><th>Area %</th><th>Centroid Witness ({ax}, {ay})</th><th>Counts</th><th>Precision</th><th>Recall</th><th>FPR</th><th>F1</th></tr></thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
{js_esc}
const CELLS = {detail_data};
function selectCell(idx) {{
  document.querySelectorAll('.poly-cell, .poly-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const c = CELLS[idx];
  if (!c) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Polygon #C' + esc(c.index) + '</strong> [' + esc(c.status) + '] &middot; Area <code>' + esc(c.area) + '</code> (' + esc(c.area_pct) + ' of 2D plane) &middot; Centroid witness <code>' + esc(c.witness) + '</code><br/>' +
    '<strong>Counts:</strong> ' + esc(c.counts) + ' (' + esc(c.extra_counts) + ')<br/>' +
    '<strong>Metrics:</strong> ' + esc(c.metrics) + '<br/>' +
    '<strong>Exact vertices:</strong> <code>' + esc(c.vertices) + '</code>';
}}
document.querySelectorAll('.poly-cell, .poly-row').forEach(el => {{
  el.addEventListener('click', () => selectCell(Number(el.dataset.idx)));
  el.addEventListener('mouseenter', () => selectCell(Number(el.dataset.idx)));
}});
if (CELLS.length > 0) selectCell({default_idx});
</script>
</body>
</html>
"##,
        title = html_escape(&report.graph_id),
        ax = html_escape(&report.axis_x),
        ay = html_escape(&report.axis_y),
        xlo = html_escape(&format_tick(report.x_lo)),
        xhi = html_escape(&format_tick(report.x_hi)),
        ylo = html_escape(&format_tick(report.y_lo)),
        yhi = html_escape(&format_tick(report.y_hi)),
        output = html_escape(&report.output),
        pos = html_escape(&report.positive_label),
        n_rec = report.evaluated_records,
        n_lines = report.separating_lines_count,
        n_cells = report.cells_count,
        n_regions = report.regions_count,
        regions_plural = if report.regions_count == 1 { "" } else { "s" },
        listing_note = if report.cells_listed {
            String::new()
        } else {
            format!(
                " (not drawn: more than {})",
                crate::tune2d::MAX_LISTED_TUNE_CELLS_2D
            )
        },
        best_banner = best_banner,
        svg_polys = svg_polys,
        svg_plateau_overlays = svg_plateau_overlays,
        svg_best_overlay = svg_best_overlay,
        ticks_svg = ticks_svg,
        rows_html = rows_html,
        detail_data = detail_data,
        js_esc = JS_HTML_ESCAPE,
        default_idx = default_idx,
    )
}

#[cfg(test)]
mod tests {
    use super::json_escape;
    use graphula_ir::{parse_json, JsonValue};

    #[test]
    fn json_escape_handles_control_chars_script_tags_and_line_separators() {
        let raw = "a\x00\x08\x0c\x1fb</script>\u{2028}\u{2029}\"\\";
        let escaped = json_escape(raw);
        assert!(!escaped.contains('\x00'));
        assert!(!escaped.contains('\x08'));
        assert!(!escaped.contains('\x0c'));
        assert!(!escaped.contains('\x1f'));
        assert!(!escaped.contains('<'));
        assert!(!escaped.contains('>'));
        assert!(!escaped.contains('\u{2028}'));
        assert!(!escaped.contains('\u{2029}'));
        assert!(escaped.contains("\\u0000"));
        assert!(escaped.contains("\\u001f"));
        assert!(escaped.contains("\\u003c/script\\u003e"));
        assert!(escaped.contains("\\u2028\\u2029"));

        let parsed = parse_json(&format!("\"{}\"", escaped)).expect("valid JSON string");
        assert_eq!(parsed, JsonValue::Str(raw.to_string()));
    }
}
