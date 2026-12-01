use graphula_ir::{Outcome, Rational};

use crate::engine::{Atlas, BoundaryKind};
use crate::optimize::{OptimizeReport1D, OptimizeReport2D};
use crate::poly2d::{Atlas2D, CellFormula2D};
use crate::pwa::CellFormula;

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

fn palette(idx: usize) -> &'static str {
    const COLORS: &[&str] = &[
        "#2563eb", "#0891b2", "#059669", "#d97706", "#dc2626", "#7c3aed", "#db2777", "#4f46e5",
        "#0d9488", "#ca8a04", "#ea580c", "#9333ea",
    ];
    COLORS[idx % COLORS.len()]
}

fn project_coord(
    val: Rational,
    lo: Rational,
    span: Rational,
    px_lo: i128,
    px_span: i128,
) -> String {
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

/// Generates a zero-dependency, self-contained interactive HTML + SVG explorer for a 1D regime atlas
/// (optionally overlaying an exact 1D optimization optimum).
pub fn render_atlas_1d_html(atlas: &Atlas, opt: Option<&OptimizeReport1D>) -> String {
    let span = atlas.hi.checked_sub(atlas.lo).unwrap_or(Rational::ONE);
    let mut svg_rects = String::new();
    let mut rows_html = String::new();
    let mut detail_data = String::from("[");

    for (i, reg) in atlas.regimes.iter().enumerate() {
        let x0 = project_coord(reg.interval.lo, atlas.lo, span, 40, 820);
        let x1 = project_coord(reg.interval.hi, atlas.lo, span, 40, 820);
        let w_rat = reg
            .interval
            .hi
            .checked_sub(reg.interval.lo)
            .and_then(|d| d.checked_div(span))
            .and_then(|r| r.checked_mul(Rational::from_int(820)))
            .unwrap_or(Rational::from_int(4));
        let w_px = if w_rat < Rational::from_int(2) {
            "2".to_string()
        } else {
            w_rat.to_fixed_decimal(2)
        };
        let color = palette(i);
        svg_rects.push_str(&format!(
            "<rect class=\"regime-cell\" data-idx=\"{}\" x=\"{}\" y=\"36\" width=\"{}\" height=\"110\" rx=\"4\" fill=\"{}\" fill-opacity=\"0.78\" stroke=\"#0f172a\" stroke-width=\"1.5\" tabindex=\"0\"/>\n",
            i, x0, w_px, color
        ));
        let _ = x1;

        let mut outs_summary = Vec::new();
        for (oid, ro) in &reg.outputs {
            let txt = match &ro.formula {
                Outcome::Determined(CellFormula::Num(aff)) => {
                    format!(
                        "{} = {} (slope {})",
                        oid,
                        aff.to_formula_string(&atlas.axis),
                        aff.slope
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

        rows_html.push_str(&format!(
            "<tr class=\"regime-row\" data-idx=\"{}\"><td><span class=\"swatch\" style=\"background:{}\"></span>R{}</td><td><code>{}</code></td><td>{}</td><td>{}</td></tr>\n",
            i,
            color,
            reg.index,
            html_escape(&reg.interval.to_notation()),
            html_escape(&summary_joined),
            html_escape(&branches.join(", "))
        ));

        if i > 0 {
            detail_data.push(',');
        }
        detail_data.push_str(&format!(
            "{{\"index\":{},\"interval\":\"{}\",\"outputs\":\"{}\",\"branches\":\"{}\",\"citations\":\"{}\"}}",
            reg.index,
            json_escape(&reg.interval.to_notation()),
            json_escape(&summary_joined),
            json_escape(&branches.join(", ")),
            json_escape(&cites.join("; "))
        ));
    }
    detail_data.push(']');

    let mut boundary_markers = String::new();
    for b in &atlas.boundaries {
        let bx = project_coord(b.at, atlas.lo, span, 40, 820);
        let stroke = match b.kind {
            BoundaryKind::Cliff => "#ef4444",
            BoundaryKind::LabelFlip => "#f59e0b",
            BoundaryKind::StatusChange => "#a855f7",
            _ => "#94a3b8",
        };
        let label = format!("{} @ {}", b.kind.as_str(), b.at);
        boundary_markers.push_str(&format!(
            "<line x1=\"{}\" y1=\"24\" x2=\"{}\" y2=\"162\" stroke=\"{}\" stroke-width=\"2\" stroke-dasharray=\"4,3\"><title>{}</title></line>\n",
            bx, bx, stroke, html_escape(&label)
        ));
    }

    let mut opt_overlay = String::new();
    let mut opt_banner = String::new();
    if let Some(o) = opt {
        if let Some(best) = &o.best {
            let ox = project_coord(best.optimal_at, atlas.lo, span, 40, 820);
            opt_overlay.push_str(&format!(
                "<circle cx=\"{}\" cy=\"91\" r=\"8\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.5\"><title>Optimum: {}={} => {}={}</title></circle>\n",
                ox,
                html_escape(&o.axis),
                html_escape(&best.optimal_at.to_exact_string()),
                html_escape(&o.objective),
                html_escape(&best.objective_value.to_exact_string()),
            ));
            opt_banner = format!(
                "<div class=\"banner\"><strong>Exact Optimum ({} {}):</strong> <code>{} = {}</code> &rarr; <code>{} = {}</code> (Regime #{}, attained: {})</div>",
                html_escape(o.direction.as_str()),
                html_escape(&o.objective),
                html_escape(&o.axis),
                html_escape(&best.optimal_at.to_exact_string()),
                html_escape(&o.objective),
                html_escape(&best.objective_value.to_exact_string()),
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
  .sub {{ color:var(--muted); margin:0 0 18px; font-size:0.9rem; }}
  .card {{ background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:16px; margin-bottom:16px; }}
  .banner {{ background:#064e3b; border:1px solid #10b981; border-radius:8px; padding:10px 14px; margin-bottom:14px; font-size:0.92rem; }}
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
  <h1>Graphula 1D Regime Explorer — {title}</h1>
  <p class="sub">Axis: <code>{axis}</code> in <code>[{lo}, {hi}]</code> &middot; {n_reg} exact regimes &middot; {n_bnd} boundaries &middot; zero floating point</p>
  {opt_banner}
  <div class="card">
    <svg viewBox="0 0 900 190" role="img" aria-label="1D Regime Partition">
      {svg_rects}
      {boundary_markers}
      {opt_overlay}
      <text x="40" y="180" fill="#94a3b8" font-size="11" font-family="monospace">{lo}</text>
      <text x="860" y="180" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{hi}</text>
    </svg>
  </div>
  <div class="card" id="inspector">Click or hover any regime cell to inspect its exact rational formulas, branches, and citations.</div>
  <div class="card">
    <table>
      <thead><tr><th>Regime</th><th>Interval</th><th>Exact Formulas</th><th>Active Branches</th></tr></thead>
      <tbody>{rows_html}</tbody>
    </table>
  </div>
<script>
const REGIMES = {detail_data};
function selectRegime(idx) {{
  document.querySelectorAll('.regime-cell, .regime-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const r = REGIMES[idx];
  if (!r) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Regime #' + r.index + '</strong> &middot; <code>' + r.interval + '</code><br/>' +
    '<strong>Formulas:</strong> ' + r.outputs + '<br/>' +
    '<strong>Active branches:</strong> ' + (r.branches || 'none') + '<br/>' +
    '<strong>Citations:</strong> ' + (r.citations || 'none');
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
        axis = html_escape(&atlas.axis),
        lo = html_escape(&atlas.lo.to_exact_string()),
        hi = html_escape(&atlas.hi.to_exact_string()),
        n_reg = atlas.regimes.len(),
        n_bnd = atlas.boundaries.len(),
        opt_banner = opt_banner,
        svg_rects = svg_rects,
        boundary_markers = boundary_markers,
        opt_overlay = opt_overlay,
        rows_html = rows_html,
        detail_data = detail_data,
    )
}

/// Generates a zero-dependency, self-contained interactive HTML + SVG explorer for a 2D
/// exact convex-polygon regime atlas (optionally overlaying a 2D exact optimization optimum).
pub fn render_atlas_2d_html(atlas: &Atlas2D, opt: Option<&OptimizeReport2D>) -> String {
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
                let px = project_coord(v.x, atlas.x_lo, x_span, 60, 760);
                // Invert Y so higher Y renders higher on screen.
                let rel_y =
                    v.y.checked_sub(atlas.y_lo)
                        .and_then(|d| d.checked_div(y_span))
                        .unwrap_or(Rational::ZERO);
                let py_rat = Rational::from_int(440)
                    .checked_sub(
                        rel_y
                            .checked_mul(Rational::from_int(400))
                            .unwrap_or(Rational::ZERO),
                    )
                    .unwrap_or(Rational::from_int(440));
                format!("{},{}", px, py_rat.to_fixed_decimal(2))
            })
            .collect();
        let color = palette(i);
        let wx = project_coord(reg.witness.x, atlas.x_lo, x_span, 60, 760);
        let wy_rel = reg
            .witness
            .y
            .checked_sub(atlas.y_lo)
            .and_then(|d| d.checked_div(y_span))
            .unwrap_or(Rational::ZERO);
        let wy = Rational::from_int(440)
            .checked_sub(
                wy_rel
                    .checked_mul(Rational::from_int(400))
                    .unwrap_or(Rational::ZERO),
            )
            .unwrap_or(Rational::from_int(440))
            .to_fixed_decimal(2);

        svg_polys.push_str(&format!(
            "<polygon class=\"regime-cell\" data-idx=\"{}\" points=\"{}\" fill=\"{}\" fill-opacity=\"0.72\" stroke=\"#0f172a\" stroke-width=\"1.8\"/>\n",
            i,
            pts.join(" "),
            color
        ));
        svg_polys.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" fill=\"#f8fafc\" font-size=\"11\" font-family=\"monospace\" text-anchor=\"middle\" pointer-events=\"none\">R{}</text>\n",
            wx, wy, reg.index
        ));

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

        rows_html.push_str(&format!(
            "<tr class=\"regime-row\" data-idx=\"{}\"><td><span class=\"swatch\" style=\"background:{}\"></span>R{}</td><td>{}%</td><td><code>{}</code></td><td>{}</td></tr>\n",
            i,
            color,
            reg.index,
            html_escape(&pct),
            html_escape(&reg.witness.to_string()),
            html_escape(&summary)
        ));

        if i > 0 {
            detail_data.push(',');
        }
        detail_data.push_str(&format!(
            "{{\"index\":{},\"area_pct\":\"{}%\",\"witness\":\"{}\",\"outputs\":\"{}\",\"branches\":\"{}\",\"citations\":\"{}\"}}",
            reg.index,
            json_escape(&pct),
            json_escape(&reg.witness.to_string()),
            json_escape(&summary),
            json_escape(&branches.join(", ")),
            json_escape(&cites.join("; "))
        ));
    }
    detail_data.push(']');

    let mut opt_overlay = String::new();
    let mut opt_banner = String::new();
    if let Some(o) = opt {
        if let Some(best) = &o.best {
            let ox = project_coord(best.optimal_at.x, atlas.x_lo, x_span, 60, 760);
            let oy_rel = best
                .optimal_at
                .y
                .checked_sub(atlas.y_lo)
                .and_then(|d| d.checked_div(y_span))
                .unwrap_or(Rational::ZERO);
            let oy = Rational::from_int(440)
                .checked_sub(
                    oy_rel
                        .checked_mul(Rational::from_int(400))
                        .unwrap_or(Rational::ZERO),
                )
                .unwrap_or(Rational::from_int(440))
                .to_fixed_decimal(2);
            opt_overlay.push_str(&format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"8\" fill=\"#22c55e\" stroke=\"#ffffff\" stroke-width=\"2.5\"><title>Optimum: ({}, {}) => {}</title></circle>\n",
                ox,
                oy,
                html_escape(&best.optimal_at.x.to_exact_string()),
                html_escape(&best.optimal_at.y.to_exact_string()),
                html_escape(&best.objective_value.to_exact_string())
            ));
            opt_banner = format!(
                "<div class=\"banner\"><strong>Exact 2D Optimum ({} {}):</strong> <code>({}={}, {}={})</code> &rarr; <code>{} = {}</code> (Regime #{}, attained: {})</div>",
                html_escape(o.direction.as_str()),
                html_escape(&o.objective),
                html_escape(&o.axis_x),
                html_escape(&best.optimal_at.x.to_exact_string()),
                html_escape(&o.axis_y),
                html_escape(&best.optimal_at.y.to_exact_string()),
                html_escape(&o.objective),
                html_escape(&best.objective_value.to_exact_string()),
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
<title>Graphula 2D Regime Explorer — {title}</title>
<style>
  :root {{ --bg:#0b1120; --panel:#111827; --border:#1f2937; --fg:#f1f5f9; --muted:#94a3b8; --accent:#38bdf8; }}
  * {{ box-sizing:border-box; }}
  body {{ margin:0; padding:24px; font-family:ui-sans-serif,system-ui,-apple-system,sans-serif; background:var(--bg); color:var(--fg); }}
  h1 {{ margin:0 0 6px; font-size:1.35rem; }}
  .sub {{ color:var(--muted); margin:0 0 18px; font-size:0.9rem; }}
  .card {{ background:var(--panel); border:1px solid var(--border); border-radius:10px; padding:16px; margin-bottom:16px; }}
  .banner {{ background:#064e3b; border:1px solid #10b981; border-radius:8px; padding:10px 14px; margin-bottom:14px; font-size:0.92rem; }}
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
  {opt_banner}
  <div class="card">
    <svg viewBox="0 0 860 490" role="img" aria-label="2D Convex Polygon Partition">
      {svg_polys}
      {opt_overlay}
      <text x="60" y="465" fill="#94a3b8" font-size="11" font-family="monospace">{ax}: {xlo}</text>
      <text x="820" y="465" fill="#94a3b8" font-size="11" font-family="monospace" text-anchor="end">{xhi}</text>
      <text x="12" y="48" fill="#94a3b8" font-size="11" font-family="monospace">{yhi}</text>
      <text x="12" y="442" fill="#94a3b8" font-size="11" font-family="monospace">{ylo}</text>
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
const REGIMES = {detail_data};
function selectRegime(idx) {{
  document.querySelectorAll('.regime-cell, .regime-row').forEach(el => el.classList.toggle('active', Number(el.dataset.idx) === idx));
  const r = REGIMES[idx];
  if (!r) return;
  document.getElementById('inspector').innerHTML =
    '<strong>Regime #' + r.index + '</strong> (' + r.area_pct + ' of domain) &middot; witness <code>' + r.witness + '</code><br/>' +
    '<strong>Formulas:</strong> ' + r.outputs + '<br/>' +
    '<strong>Active branches:</strong> ' + (r.branches || 'none') + '<br/>' +
    '<strong>Citations:</strong> ' + (r.citations || 'none');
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
        xlo = html_escape(&atlas.x_lo.to_exact_string()),
        xhi = html_escape(&atlas.x_hi.to_exact_string()),
        ylo = html_escape(&atlas.y_lo.to_exact_string()),
        yhi = html_escape(&atlas.y_hi.to_exact_string()),
        n_reg = atlas.regimes.len(),
        n_adj = atlas.adjacencies.len(),
        opt_banner = opt_banner,
        svg_polys = svg_polys,
        opt_overlay = opt_overlay,
        rows_html = rows_html,
        detail_data = detail_data,
    )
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
