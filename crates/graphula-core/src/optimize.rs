use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{FormulaGraph, Outcome, Rational, ValueType};

use crate::engine::{discretize_1d, eval_point, select_outputs, StateInput};
use crate::poly2d::{discretize_2d, Affine2D, CellFormula2D, Point2D};
use crate::pwa::{Affine, CellFormula, CoreError, Interval, ScalarValue};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptDirection {
    Maximize,
    Minimize,
}

impl OptDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            OptDirection::Maximize => "maximize",
            OptDirection::Minimize => "minimize",
        }
    }
}

/// Exact constraint predicate evaluated per regime cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constraint {
    NumGe { node: String, bound: Rational },
    NumLe { node: String, bound: Rational },
    NumGt { node: String, bound: Rational },
    NumLt { node: String, bound: Rational },
    NumEq { node: String, bound: Rational },
    SymEq { node: String, sym: String },
    HasTag { node: String, tag: String },
    LacksTag { node: String, tag: String },
}

impl Constraint {
    pub fn node_id(&self) -> &str {
        match self {
            Constraint::NumGe { node, .. }
            | Constraint::NumLe { node, .. }
            | Constraint::NumGt { node, .. }
            | Constraint::NumLt { node, .. }
            | Constraint::NumEq { node, .. }
            | Constraint::SymEq { node, .. }
            | Constraint::HasTag { node, .. }
            | Constraint::LacksTag { node, .. } => node.as_str(),
        }
    }

    pub fn to_expr_string(&self) -> String {
        match self {
            Constraint::NumGe { node, bound } => format!("{} >= {}", node, bound),
            Constraint::NumLe { node, bound } => format!("{} <= {}", node, bound),
            Constraint::NumGt { node, bound } => format!("{} > {}", node, bound),
            Constraint::NumLt { node, bound } => format!("{} < {}", node, bound),
            Constraint::NumEq { node, bound } => format!("{} == {}", node, bound),
            Constraint::SymEq { node, sym } => format!("{} == \"{}\"", node, sym),
            Constraint::HasTag { node, tag } => format!("{} has \"{}\"", node, tag),
            Constraint::LacksTag { node, tag } => format!("{} lacks \"{}\"", node, tag),
        }
    }

    /// Parses CLI constraint expressions using graph static types to disambiguate `==`:
    /// - `node>=val`, `node<=val`, `node>val`, `node<val`
    /// - `node==val` (Num) or `node==sym` (Sym)
    /// - `node!~tag` (LacksTag) or `node~tag` (HasTag)
    pub fn parse_for_graph(raw: &str, graph: &FormulaGraph) -> Result<Self, CoreError> {
        #[derive(Clone, Copy)]
        enum OpKind {
            Ge,
            Le,
            Eq,
            Lacks,
            Has,
            Gt,
            Lt,
        }
        let s = raw.trim();
        for (op, kind) in [
            (">=", OpKind::Ge),
            ("<=", OpKind::Le),
            ("==", OpKind::Eq),
            ("!~", OpKind::Lacks),
            ("~", OpKind::Has),
            (">", OpKind::Gt),
            ("<", OpKind::Lt),
        ] {
            if let Some((lhs, rhs)) = s.split_once(op) {
                let node = lhs.trim().to_string();
                let val_str = rhs.trim();
                if node.is_empty() || val_str.is_empty() {
                    return Err(CoreError::InvalidInput(format!(
                        "malformed constraint '{}'",
                        raw
                    )));
                }
                let node_ty = graph.node_def(&node).map(|n| n.value_type).ok_or_else(|| {
                    CoreError::InvalidInput(format!("unknown constraint node '{}'", node))
                })?;
                return match kind {
                    OpKind::Ge => {
                        ensure_num_type(&node, node_ty)?;
                        Ok(Constraint::NumGe {
                            node,
                            bound: Rational::parse_exact(val_str)?,
                        })
                    }
                    OpKind::Le => {
                        ensure_num_type(&node, node_ty)?;
                        Ok(Constraint::NumLe {
                            node,
                            bound: Rational::parse_exact(val_str)?,
                        })
                    }
                    OpKind::Gt => {
                        ensure_num_type(&node, node_ty)?;
                        Ok(Constraint::NumGt {
                            node,
                            bound: Rational::parse_exact(val_str)?,
                        })
                    }
                    OpKind::Lt => {
                        ensure_num_type(&node, node_ty)?;
                        Ok(Constraint::NumLt {
                            node,
                            bound: Rational::parse_exact(val_str)?,
                        })
                    }
                    OpKind::Eq => match node_ty {
                        ValueType::Sym => Ok(Constraint::SymEq {
                            node,
                            sym: strip_optional_quotes(val_str).to_string(),
                        }),
                        ValueType::Num | ValueType::Any => {
                            if let Ok(r) = Rational::parse_exact(val_str) {
                                Ok(Constraint::NumEq { node, bound: r })
                            } else {
                                Ok(Constraint::SymEq {
                                    node,
                                    sym: strip_optional_quotes(val_str).to_string(),
                                })
                            }
                        }
                        ValueType::Set => Err(CoreError::TypeMismatch(format!(
                            "cannot use '==' on Set node '{}'; use '~tag' or '!~tag'",
                            node
                        ))),
                    },
                    OpKind::Has => {
                        ensure_set_type(&node, node_ty)?;
                        Ok(Constraint::HasTag {
                            node,
                            tag: strip_optional_quotes(val_str).to_string(),
                        })
                    }
                    OpKind::Lacks => {
                        ensure_set_type(&node, node_ty)?;
                        Ok(Constraint::LacksTag {
                            node,
                            tag: strip_optional_quotes(val_str).to_string(),
                        })
                    }
                };
            }
        }
        Err(CoreError::InvalidInput(format!(
            "unsupported constraint syntax '{}' (expected >=, <=, >, <, ==, ~, or !~)",
            raw
        )))
    }

    pub fn satisfied_by_scalar(&self, val: &Outcome<ScalarValue>) -> bool {
        match (self, val) {
            (Constraint::NumGe { bound, .. }, Outcome::Determined(ScalarValue::Num(v))) => {
                v >= bound
            }
            (Constraint::NumLe { bound, .. }, Outcome::Determined(ScalarValue::Num(v))) => {
                v <= bound
            }
            (Constraint::NumGt { bound, .. }, Outcome::Determined(ScalarValue::Num(v))) => {
                v > bound
            }
            (Constraint::NumLt { bound, .. }, Outcome::Determined(ScalarValue::Num(v))) => {
                v < bound
            }
            (Constraint::NumEq { bound, .. }, Outcome::Determined(ScalarValue::Num(v))) => {
                v == bound
            }
            (Constraint::SymEq { sym, .. }, Outcome::Determined(ScalarValue::Sym(s))) => s == sym,
            (Constraint::HasTag { tag, .. }, Outcome::Determined(ScalarValue::Set(set))) => {
                set.contains(tag)
            }
            (Constraint::LacksTag { tag, .. }, Outcome::Determined(ScalarValue::Set(set))) => {
                !set.contains(tag)
            }
            _ => false,
        }
    }
}

fn strip_optional_quotes(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| s.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
        .unwrap_or(s)
}

fn ensure_num_type(node: &str, ty: ValueType) -> Result<(), CoreError> {
    if ty == ValueType::Num || ty == ValueType::Any {
        Ok(())
    } else {
        Err(CoreError::TypeMismatch(format!(
            "numeric constraint requires Num node, but '{}' has type {:?}",
            node, ty
        )))
    }
}

fn ensure_set_type(node: &str, ty: ValueType) -> Result<(), CoreError> {
    if ty == ValueType::Set || ty == ValueType::Any {
        Ok(())
    } else {
        Err(CoreError::TypeMismatch(format!(
            "tag constraint requires Set node, but '{}' has type {:?}",
            node, ty
        )))
    }
}

// --- Interval & Convex Polygon Clipping Helpers ---

fn intersect_intervals(a: Interval, b: Interval) -> Option<Interval> {
    let (lo, lo_inc) = if a.lo > b.lo {
        (a.lo, a.lo_inc)
    } else if b.lo > a.lo {
        (b.lo, b.lo_inc)
    } else {
        (a.lo, a.lo_inc && b.lo_inc)
    };
    let (hi, hi_inc) = if a.hi < b.hi {
        (a.hi, a.hi_inc)
    } else if b.hi < a.hi {
        (b.hi, b.hi_inc)
    } else {
        (a.hi, a.hi_inc && b.hi_inc)
    };
    if lo > hi || (lo == hi && !(lo_inc && hi_inc)) {
        None
    } else {
        Some(Interval {
            lo,
            lo_inc,
            hi,
            hi_inc,
        })
    }
}

/// Solves `aff(x) op bound` over the interval `intv` exactly.
fn clip_interval_affine(
    intv: Interval,
    aff: Affine,
    constraint: &Constraint,
) -> Result<Option<Interval>, CoreError> {
    enum Rel {
        Ge,
        Gt,
        Le,
        Lt,
        Eq,
    }
    let (rel, bound) = match constraint {
        Constraint::NumGe { bound, .. } => (Rel::Ge, *bound),
        Constraint::NumGt { bound, .. } => (Rel::Gt, *bound),
        Constraint::NumLe { bound, .. } => (Rel::Le, *bound),
        Constraint::NumLt { bound, .. } => (Rel::Lt, *bound),
        Constraint::NumEq { bound, .. } => (Rel::Eq, *bound),
        _ => return Ok(Some(intv)),
    };

    let c = aff.intercept.checked_sub(bound)?;
    if aff.slope.is_zero() {
        let holds = match rel {
            Rel::Ge => c >= Rational::ZERO,
            Rel::Gt => c > Rational::ZERO,
            Rel::Le => c <= Rational::ZERO,
            Rel::Lt => c < Rational::ZERO,
            Rel::Eq => c.is_zero(),
        };
        return Ok(if holds { Some(intv) } else { None });
    }

    // root: slope * x + c == 0  =>  x = -c / slope
    let root = c.checked_neg()?.checked_div(aff.slope)?;
    let pos = aff.slope.is_positive();
    let req = match (rel, pos) {
        (Rel::Eq, _) => Interval::point(root),
        (Rel::Ge, true) | (Rel::Le, false) => Interval {
            lo: root,
            lo_inc: true,
            hi: intv.hi,
            hi_inc: intv.hi_inc,
        },
        (Rel::Gt, true) | (Rel::Lt, false) => Interval {
            lo: root,
            lo_inc: false,
            hi: intv.hi,
            hi_inc: intv.hi_inc,
        },
        (Rel::Le, true) | (Rel::Ge, false) => Interval {
            lo: intv.lo,
            lo_inc: intv.lo_inc,
            hi: root,
            hi_inc: true,
        },
        (Rel::Lt, true) | (Rel::Gt, false) => Interval {
            lo: intv.lo,
            lo_inc: intv.lo_inc,
            hi: root,
            hi_inc: false,
        },
    };
    if req.lo > req.hi || (req.lo == req.hi && !(req.lo_inc && req.hi_inc)) {
        return Ok(None);
    }
    Ok(intersect_intervals(intv, req))
}

fn dedup_points(raw: Vec<Point2D>) -> Vec<Point2D> {
    let mut out: Vec<Point2D> = Vec::with_capacity(raw.len());
    for p in raw {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    // Also remove any non-adjacent duplicates that can appear in degenerate 1D clips.
    let mut uniq = Vec::with_capacity(out.len());
    for p in out {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq
}

/// Exact Sutherland-Hodgman clip preserving 2D polygons, 1D segments, AND 0D single vertices
/// satisfying `a*x + b*y + c >= 0`.
fn clip_vertices_halfspace(
    verts: &[Point2D],
    a: Rational,
    b: Rational,
    c: Rational,
) -> Result<Vec<Point2D>, CoreError> {
    if verts.is_empty() {
        return Ok(Vec::new());
    }
    let eval_pt = |p: Point2D| -> Result<Rational, CoreError> {
        Ok(a.checked_mul(p.x)?
            .checked_add(b.checked_mul(p.y)?)?
            .checked_add(c)?)
    };
    if verts.len() == 1 {
        return if eval_pt(verts[0])? >= Rational::ZERO {
            Ok(vec![verts[0]])
        } else {
            Ok(Vec::new())
        };
    }
    if verts.len() == 2 {
        let p = verts[0];
        let q = verts[1];
        let vp = eval_pt(p)?;
        let vq = eval_pt(q)?;
        let p_in = vp >= Rational::ZERO;
        let q_in = vq >= Rational::ZERO;
        if p_in && q_in {
            return Ok(vec![p, q]);
        }
        if !p_in && !q_in {
            return Ok(Vec::new());
        }
        let denom = vp.checked_sub(vq)?;
        let t = vp.checked_div(denom)?;
        let ix = p.x.checked_add(t.checked_mul(q.x.checked_sub(p.x)?)?)?;
        let iy = p.y.checked_add(t.checked_mul(q.y.checked_sub(p.y)?)?)?;
        let inter = Point2D { x: ix, y: iy };
        return Ok(dedup_points(if p_in {
            vec![p, inter]
        } else {
            vec![inter, q]
        }));
    }

    let n = verts.len();
    let mut vals = Vec::with_capacity(n);
    for &v in verts {
        vals.push(eval_pt(v)?);
    }
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..n {
        let j = (i + 1) % n;
        let p = verts[i];
        let q = verts[j];
        let vp = vals[i];
        let vq = vals[j];
        let p_in = vp >= Rational::ZERO;
        let q_in = vq >= Rational::ZERO;
        if p_in {
            out.push(p);
        }
        if p_in != q_in {
            let denom = vp.checked_sub(vq)?;
            let t = vp.checked_div(denom)?;
            let ix = p.x.checked_add(t.checked_mul(q.x.checked_sub(p.x)?)?)?;
            let iy = p.y.checked_add(t.checked_mul(q.y.checked_sub(p.y)?)?)?;
            out.push(Point2D { x: ix, y: iy });
        }
    }
    Ok(dedup_points(out))
}

fn clip_vertices_affine2d(
    verts: &[Point2D],
    aff: Affine2D,
    constraint: &Constraint,
) -> Result<(Vec<Point2D>, bool), CoreError> {
    match constraint {
        Constraint::NumGe { bound, .. } => {
            let c = aff.c.checked_sub(*bound)?;
            Ok((clip_vertices_halfspace(verts, aff.ax, aff.ay, c)?, false))
        }
        Constraint::NumGt { bound, .. } => {
            let c = aff.c.checked_sub(*bound)?;
            let clipped = clip_vertices_halfspace(verts, aff.ax, aff.ay, c)?;
            // Must have at least one strictly > 0 point to be non-empty under strict `>`.
            let mut has_strict = false;
            for &v in &clipped {
                if aff.eval(v)? > *bound {
                    has_strict = true;
                    break;
                }
            }
            if has_strict {
                Ok((clipped, true))
            } else {
                Ok((Vec::new(), true))
            }
        }
        Constraint::NumLe { bound, .. } => {
            let c = bound.checked_sub(aff.c)?;
            Ok((
                clip_vertices_halfspace(verts, aff.ax.checked_neg()?, aff.ay.checked_neg()?, c)?,
                false,
            ))
        }
        Constraint::NumLt { bound, .. } => {
            let c = bound.checked_sub(aff.c)?;
            let clipped =
                clip_vertices_halfspace(verts, aff.ax.checked_neg()?, aff.ay.checked_neg()?, c)?;
            let mut has_strict = false;
            for &v in &clipped {
                if aff.eval(v)? < *bound {
                    has_strict = true;
                    break;
                }
            }
            if has_strict {
                Ok((clipped, true))
            } else {
                Ok((Vec::new(), true))
            }
        }
        Constraint::NumEq { bound, .. } => {
            let c_ge = aff.c.checked_sub(*bound)?;
            let step1 = clip_vertices_halfspace(verts, aff.ax, aff.ay, c_ge)?;
            let c_le = bound.checked_sub(aff.c)?;
            let step2 = clip_vertices_halfspace(
                &step1,
                aff.ax.checked_neg()?,
                aff.ay.checked_neg()?,
                c_le,
            )?;
            Ok((step2, false))
        }
        _ => Ok((verts.to_vec(), false)),
    }
}

fn is_better(
    cand_val: Rational,
    cand_attained: bool,
    best_val: Rational,
    best_attained: bool,
    dir: OptDirection,
) -> bool {
    match dir {
        OptDirection::Maximize => {
            cand_val > best_val || (cand_val == best_val && cand_attained && !best_attained)
        }
        OptDirection::Minimize => {
            cand_val < best_val || (cand_val == best_val && cand_attained && !best_attained)
        }
    }
}

// --- 1D Exact Constrained Optimizer ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegimeOpt1D {
    pub regime_index: usize,
    pub feasible_interval: Interval,
    pub optimal_at: Rational,
    pub objective_value: Rational,
    pub attained: bool,
    pub plateau: bool,
    pub formula: Affine,
    pub outputs_at_optimum: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizeReport1D {
    pub graph_id: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub objective: String,
    pub direction: OptDirection,
    pub constraints: Vec<Constraint>,
    pub total_regimes: usize,
    pub feasible_regimes: usize,
    pub infeasible_regimes: usize,
    pub best: Option<RegimeOpt1D>,
    pub per_regime: Vec<RegimeOpt1D>,
}

#[allow(clippy::too_many_arguments)]
pub fn optimize_1d(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    state: &StateInput,
    objective: &str,
    direction: OptDirection,
    constraints: &[Constraint],
    extra_outputs: &[String],
) -> Result<OptimizeReport1D, CoreError> {
    let obj_ty = graph
        .node_def(objective)
        .map(|n| n.value_type)
        .ok_or_else(|| {
            CoreError::InvalidInput(format!("unknown objective node '{}'", objective))
        })?;
    ensure_num_type(objective, obj_ty)?;

    let mut req_nodes: BTreeSet<String> = BTreeSet::new();
    req_nodes.insert(objective.to_string());
    for c in constraints {
        req_nodes.insert(c.node_id().to_string());
    }
    for o in extra_outputs {
        req_nodes.insert(o.clone());
    }
    let node_list: Vec<String> = req_nodes.into_iter().collect();
    let atlas = discretize_1d(graph, axis, lo, hi, state, &node_list)?;

    let mut report_outputs: Vec<String> = vec![objective.to_string()];
    for o in extra_outputs {
        if !report_outputs.contains(o) {
            report_outputs.push(o.clone());
        }
    }
    for c in constraints {
        let nid = c.node_id().to_string();
        if !report_outputs.contains(&nid) {
            report_outputs.push(nid);
        }
    }

    let mut per_regime = Vec::new();
    let mut infeasible = 0usize;

    for reg in &atlas.regimes {
        let obj_aff = match &reg.outputs[objective].formula {
            Outcome::Determined(CellFormula::Num(aff)) => *aff,
            _ => {
                infeasible += 1;
                continue;
            }
        };

        let mut feas = reg.interval;
        let mut ok = true;
        for c in constraints {
            let cell_out = &reg.outputs[c.node_id()].formula;
            match (c, cell_out) {
                (Constraint::SymEq { sym, .. }, Outcome::Determined(CellFormula::Sym(s))) => {
                    if s != sym {
                        ok = false;
                        break;
                    }
                }
                (Constraint::HasTag { tag, .. }, Outcome::Determined(CellFormula::Set(set))) => {
                    if !set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (Constraint::LacksTag { tag, .. }, Outcome::Determined(CellFormula::Set(set))) => {
                    if set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::NumGe { .. }
                    | Constraint::NumLe { .. }
                    | Constraint::NumGt { .. }
                    | Constraint::NumLt { .. }
                    | Constraint::NumEq { .. },
                    Outcome::Determined(CellFormula::Num(aff)),
                ) => match clip_interval_affine(feas, *aff, c)? {
                    Some(next) => feas = next,
                    None => {
                        ok = false;
                        break;
                    }
                },
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            infeasible += 1;
            continue;
        }

        let (opt_x, mut attained, plateau) = if obj_aff.slope.is_zero() {
            let x = if feas.lo_inc {
                feas.lo
            } else if feas.hi_inc {
                feas.hi
            } else {
                feas.midpoint()?
            };
            (x, true, true)
        } else {
            let want_hi = match direction {
                OptDirection::Maximize => obj_aff.slope.is_positive(),
                OptDirection::Minimize => obj_aff.slope.is_negative(),
            };
            if want_hi {
                (feas.hi, feas.hi_inc, false)
            } else {
                (feas.lo, feas.lo_inc, false)
            }
        };
        let obj_val = obj_aff.eval(opt_x)?;

        // Point-verify closed attainment directly against the full graph evaluator.
        let mut outputs_at_opt = BTreeMap::new();
        for oid in &report_outputs {
            let v = match &reg.outputs[oid].formula {
                Outcome::Determined(f) => Outcome::Determined(f.eval_at(opt_x)?),
                Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
                Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
            };
            outputs_at_opt.insert(oid.clone(), v);
        }
        if attained {
            let mut st = state.clone();
            st.params.insert(axis.to_string(), Some(opt_x));
            let pt = eval_point(graph, &st, None, &report_outputs)?;
            let pt_matches_obj =
                pt.outputs.get(objective) == Some(&Outcome::Determined(ScalarValue::Num(obj_val)));
            let pt_satisfies = constraints.iter().all(|c| {
                pt.outputs
                    .get(c.node_id())
                    .is_some_and(|v| c.satisfied_by_scalar(v))
            });
            if pt_matches_obj && pt_satisfies {
                outputs_at_opt = pt.outputs;
            } else {
                attained = false;
            }
        }

        per_regime.push(RegimeOpt1D {
            regime_index: reg.index,
            feasible_interval: feas,
            optimal_at: opt_x,
            objective_value: obj_val,
            attained,
            plateau,
            formula: obj_aff,
            outputs_at_optimum: outputs_at_opt,
            active_branches: reg.active_branches.clone(),
            citations: reg.citations.clone(),
        });
    }

    // Sort feasible regimes best-first.
    per_regime.sort_by(|a, b| {
        let ord = match direction {
            OptDirection::Maximize => b.objective_value.cmp(&a.objective_value),
            OptDirection::Minimize => a.objective_value.cmp(&b.objective_value),
        };
        ord.then_with(|| b.attained.cmp(&a.attained))
            .then_with(|| a.optimal_at.cmp(&b.optimal_at))
    });

    let best = per_regime.first().cloned();
    Ok(OptimizeReport1D {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        objective: objective.to_string(),
        direction,
        constraints: constraints.to_vec(),
        total_regimes: atlas.regimes.len(),
        feasible_regimes: per_regime.len(),
        infeasible_regimes: infeasible,
        best,
        per_regime,
    })
}

// --- 2D Exact Constrained Polyhedral Optimizer ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegimeOpt2D {
    pub regime_index: usize,
    pub feasible_vertices: Vec<Point2D>,
    pub optimal_at: Point2D,
    pub objective_value: Rational,
    pub attained: bool,
    pub formula: Affine2D,
    pub outputs_at_optimum: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptimizeReport2D {
    pub graph_id: String,
    pub axis_x: String,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub axis_y: String,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub objective: String,
    pub direction: OptDirection,
    pub constraints: Vec<Constraint>,
    pub total_regimes: usize,
    pub feasible_regimes: usize,
    pub infeasible_regimes: usize,
    pub best: Option<RegimeOpt2D>,
    pub per_regime: Vec<RegimeOpt2D>,
}

#[allow(clippy::too_many_arguments)]
pub fn optimize_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    state: &StateInput,
    objective: &str,
    direction: OptDirection,
    constraints: &[Constraint],
    extra_outputs: &[String],
    max_cells: usize,
) -> Result<OptimizeReport2D, CoreError> {
    let obj_ty = graph
        .node_def(objective)
        .map(|n| n.value_type)
        .ok_or_else(|| {
            CoreError::InvalidInput(format!("unknown objective node '{}'", objective))
        })?;
    ensure_num_type(objective, obj_ty)?;

    let mut req_nodes: BTreeSet<String> = BTreeSet::new();
    req_nodes.insert(objective.to_string());
    for c in constraints {
        req_nodes.insert(c.node_id().to_string());
    }
    for o in extra_outputs {
        req_nodes.insert(o.clone());
    }
    let node_list: Vec<String> = req_nodes.into_iter().collect();
    let atlas = discretize_2d(
        graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, state, &node_list, max_cells,
    )?;

    let mut report_outputs: Vec<String> = vec![objective.to_string()];
    for o in extra_outputs {
        if !report_outputs.contains(o) {
            report_outputs.push(o.clone());
        }
    }
    for c in constraints {
        let nid = c.node_id().to_string();
        if !report_outputs.contains(&nid) {
            report_outputs.push(nid);
        }
    }

    let mut per_regime = Vec::new();
    let mut infeasible = 0usize;

    for reg in &atlas.regimes {
        let obj_aff = match &reg.outputs[objective].formula {
            Outcome::Determined(CellFormula2D::Num(aff)) => *aff,
            _ => {
                infeasible += 1;
                continue;
            }
        };

        let mut verts = reg.polygon.vertices.clone();
        let mut ok = true;
        for c in constraints {
            let cell_out = &reg.outputs[c.node_id()].formula;
            match (c, cell_out) {
                (Constraint::SymEq { sym, .. }, Outcome::Determined(CellFormula2D::Sym(s))) => {
                    if s != sym {
                        ok = false;
                        break;
                    }
                }
                (Constraint::HasTag { tag, .. }, Outcome::Determined(CellFormula2D::Set(set))) => {
                    if !set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::LacksTag { tag, .. },
                    Outcome::Determined(CellFormula2D::Set(set)),
                ) => {
                    if set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::NumGe { .. }
                    | Constraint::NumLe { .. }
                    | Constraint::NumGt { .. }
                    | Constraint::NumLt { .. }
                    | Constraint::NumEq { .. },
                    Outcome::Determined(CellFormula2D::Num(aff)),
                ) => {
                    let (next_v, _) = clip_vertices_affine2d(&verts, *aff, c)?;
                    if next_v.is_empty() {
                        ok = false;
                        break;
                    }
                    verts = next_v;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || verts.is_empty() {
            infeasible += 1;
            continue;
        }

        // Fundamental Theorem of Linear Programming: exact extremum on a convex hull lies at a vertex.
        let mut best_pt = verts[0];
        let mut best_val = obj_aff.eval(best_pt)?;
        let mut best_attained = false;
        let mut best_outputs = BTreeMap::new();

        // Evaluate all vertices and verify point attainment (preferring attained vertices on ties).
        for (idx, &pt) in verts.iter().enumerate() {
            let val = obj_aff.eval(pt)?;
            let mut st = state.clone();
            st.params.insert(axis_x.to_string(), Some(pt.x));
            st.params.insert(axis_y.to_string(), Some(pt.y));
            let eval = eval_point(graph, &st, None, &report_outputs)?;
            let attained = eval.outputs.get(objective)
                == Some(&Outcome::Determined(ScalarValue::Num(val)))
                && constraints.iter().all(|c| {
                    eval.outputs
                        .get(c.node_id())
                        .is_some_and(|v| c.satisfied_by_scalar(v))
                });

            let take = idx == 0
                || is_better(val, attained, best_val, best_attained, direction)
                || (val == best_val && attained == best_attained && pt < best_pt);
            if take {
                best_pt = pt;
                best_val = val;
                best_attained = attained;
                if attained {
                    best_outputs = eval.outputs;
                } else {
                    let mut m = BTreeMap::new();
                    for oid in &report_outputs {
                        let v = match &reg.outputs[oid].formula {
                            Outcome::Determined(f) => Outcome::Determined(f.eval_at(pt)?),
                            Outcome::Unresolved(u) => Outcome::Unresolved(u.clone()),
                            Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
                        };
                        m.insert(oid.clone(), v);
                    }
                    best_outputs = m;
                }
            }
        }

        per_regime.push(RegimeOpt2D {
            regime_index: reg.index,
            feasible_vertices: verts,
            optimal_at: best_pt,
            objective_value: best_val,
            attained: best_attained,
            formula: obj_aff,
            outputs_at_optimum: best_outputs,
            active_branches: reg.active_branches.clone(),
            citations: reg.citations.clone(),
        });
    }

    per_regime.sort_by(|a, b| {
        let ord = match direction {
            OptDirection::Maximize => b.objective_value.cmp(&a.objective_value),
            OptDirection::Minimize => a.objective_value.cmp(&b.objective_value),
        };
        ord.then_with(|| b.attained.cmp(&a.attained))
            .then_with(|| a.optimal_at.cmp(&b.optimal_at))
    });

    let best = per_regime.first().cloned();
    Ok(OptimizeReport2D {
        graph_id: graph.id.clone(),
        axis_x: axis_x.to_string(),
        x_lo,
        x_hi,
        axis_y: axis_y.to_string(),
        y_lo,
        y_hi,
        objective: objective.to_string(),
        direction,
        constraints: constraints.to_vec(),
        total_regimes: atlas.regimes.len(),
        feasible_regimes: per_regime.len(),
        infeasible_regimes: infeasible,
        best,
        per_regime,
    })
}

// --- Exact Minimal-Perturbation Counterfactual Flip Solvers (1D & 2D L1) ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionableFlip1D {
    pub step: Rational,
    pub target_at: Rational,
    pub delta: Rational,
    pub distance: Rational,
    pub outputs_at_target: BTreeMap<String, Outcome<ScalarValue>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipCandidate1D {
    pub regime_index: usize,
    pub target_at: Rational,
    pub delta: Rational,
    pub distance: Rational,
    pub attained: bool,
    pub actionable: Option<ActionableFlip1D>,
    pub outputs_at_target: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipReport1D {
    pub graph_id: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub start_at: Rational,
    pub step: Option<Rational>,
    pub start_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub targets: Vec<Constraint>,
    pub already_satisfied: bool,
    pub best: Option<FlipCandidate1D>,
    pub candidates: Vec<FlipCandidate1D>,
}

fn floor_div_rat(x: Rational, step: Rational) -> Result<i128, CoreError> {
    let q = x.checked_div(step)?;
    Ok(q.num().div_euclid(q.den()))
}

#[allow(clippy::too_many_arguments)]
fn snap_actionable_1d(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    start_at: Rational,
    exact_at: Rational,
    step: Rational,
    state: &StateInput,
    targets: &[Constraint],
    node_list: &[String],
) -> Result<Option<ActionableFlip1D>, CoreError> {
    let base_k = floor_div_rat(exact_at, step)?;
    let mut cands: Vec<Rational> = Vec::new();
    for dk in -2i128..=2i128 {
        if let Some(k) = base_k.checked_add(dk) {
            let v = Rational::from_int(k).checked_mul(step)?;
            if v >= lo && v <= hi && !cands.contains(&v) {
                cands.push(v);
            }
        }
    }
    if start_at >= lo && start_at <= hi && !cands.contains(&start_at) {
        cands.push(start_at);
    }
    let mut best: Option<ActionableFlip1D> = None;
    for v in cands {
        let mut st = state.clone();
        st.params.insert(axis.to_string(), Some(v));
        let ev = eval_point(graph, &st, None, node_list)?;
        let ok = targets.iter().all(|c| {
            ev.outputs
                .get(c.node_id())
                .is_some_and(|val| c.satisfied_by_scalar(val))
        });
        if !ok {
            continue;
        }
        let delta = v.checked_sub(start_at)?;
        let distance = delta.checked_abs()?;
        let take = match &best {
            None => true,
            Some(prev) => {
                distance < prev.distance || (distance == prev.distance && v < prev.target_at)
            }
        };
        if take {
            best = Some(ActionableFlip1D {
                step,
                target_at: v,
                delta,
                distance,
                outputs_at_target: ev.outputs,
            });
        }
    }
    Ok(best)
}

#[allow(clippy::too_many_arguments)]
pub fn flip_1d(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    start_at: Rational,
    state: &StateInput,
    targets: &[Constraint],
    extra_outputs: &[String],
    step: Option<Rational>,
) -> Result<FlipReport1D, CoreError> {
    if targets.is_empty() {
        return Err(CoreError::InvalidInput(
            "flip requires at least one --target constraint".to_string(),
        ));
    }
    if let Some(s) = step {
        if !s.is_positive() {
            return Err(CoreError::InvalidInput(format!(
                "flip --step must be strictly positive, got {}",
                s
            )));
        }
    }
    let mut req_nodes: BTreeSet<String> = BTreeSet::new();
    for c in targets {
        req_nodes.insert(c.node_id().to_string());
    }
    for o in extra_outputs {
        req_nodes.insert(o.clone());
    }
    let node_list: Vec<String> = req_nodes.into_iter().collect();

    let mut st_start = state.clone();
    st_start.params.insert(axis.to_string(), Some(start_at));
    let start_eval = eval_point(graph, &st_start, None, &node_list)?;
    let already_satisfied = targets.iter().all(|c| {
        start_eval
            .outputs
            .get(c.node_id())
            .is_some_and(|v| c.satisfied_by_scalar(v))
    });

    let atlas = discretize_1d(graph, axis, lo, hi, state, &node_list)?;
    let mut candidates = Vec::new();

    for reg in &atlas.regimes {
        let mut feas = reg.interval;
        let mut ok = true;
        for c in targets {
            let cell_out = &reg.outputs[c.node_id()].formula;
            match (c, cell_out) {
                (Constraint::SymEq { sym, .. }, Outcome::Determined(CellFormula::Sym(s))) => {
                    if s != sym {
                        ok = false;
                        break;
                    }
                }
                (Constraint::HasTag { tag, .. }, Outcome::Determined(CellFormula::Set(set))) => {
                    if !set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (Constraint::LacksTag { tag, .. }, Outcome::Determined(CellFormula::Set(set))) => {
                    if set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::NumGe { .. }
                    | Constraint::NumLe { .. }
                    | Constraint::NumGt { .. }
                    | Constraint::NumLt { .. }
                    | Constraint::NumEq { .. },
                    Outcome::Determined(CellFormula::Num(aff)),
                ) => match clip_interval_affine(feas, *aff, c)? {
                    Some(next) => feas = next,
                    None => {
                        ok = false;
                        break;
                    }
                },
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }

        let (target_at, mut attained) = if feas.contains(start_at) {
            (start_at, true)
        } else if start_at < feas.lo || (start_at == feas.lo && !feas.lo_inc) {
            (feas.lo, feas.lo_inc)
        } else {
            (feas.hi, feas.hi_inc)
        };
        let delta = target_at.checked_sub(start_at)?;
        let distance = delta.checked_abs()?;

        let mut st_t = state.clone();
        st_t.params.insert(axis.to_string(), Some(target_at));
        let eval_t = eval_point(graph, &st_t, None, &node_list)?;
        let pt_ok = targets.iter().all(|c| {
            eval_t
                .outputs
                .get(c.node_id())
                .is_some_and(|v| c.satisfied_by_scalar(v))
        });
        let outputs_at_target = if attained && pt_ok {
            eval_t.outputs
        } else {
            attained = false;
            let mut m = BTreeMap::new();
            for oid in &node_list {
                let v = match &reg.outputs[oid].formula {
                    Outcome::Determined(f) => Outcome::Determined(f.eval_at(target_at)?),
                    Outcome::Unresolved(u) => Outcome::Unresolved(u.clone()),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
                };
                m.insert(oid.clone(), v);
            }
            m
        };

        let actionable = match step {
            Some(s) => snap_actionable_1d(
                graph, axis, lo, hi, start_at, target_at, s, state, targets, &node_list,
            )?,
            None => None,
        };

        candidates.push(FlipCandidate1D {
            regime_index: reg.index,
            target_at,
            delta,
            distance,
            attained,
            actionable,
            outputs_at_target,
            active_branches: reg.active_branches.clone(),
            citations: reg.citations.clone(),
        });
    }

    candidates.sort_by(|a, b| {
        a.distance
            .cmp(&b.distance)
            .then_with(|| b.attained.cmp(&a.attained))
            .then_with(|| a.target_at.cmp(&b.target_at))
    });
    let best = candidates.first().cloned();

    Ok(FlipReport1D {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        start_at,
        step,
        start_outputs: start_eval.outputs,
        targets: targets.to_vec(),
        already_satisfied,
        best,
        candidates,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionableFlip2D {
    pub step: Rational,
    pub target_at: Point2D,
    pub delta_x: Rational,
    pub delta_y: Rational,
    pub weighted_l1_distance: Rational,
    pub outputs_at_target: BTreeMap<String, Outcome<ScalarValue>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipCandidate2D {
    pub regime_index: usize,
    pub target_at: Point2D,
    pub delta_x: Rational,
    pub delta_y: Rational,
    pub weighted_l1_distance: Rational,
    pub attained: bool,
    pub actionable: Option<ActionableFlip2D>,
    pub outputs_at_target: BTreeMap<String, Outcome<ScalarValue>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlipReport2D {
    pub graph_id: String,
    pub axis_x: String,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub axis_y: String,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub start_at: Point2D,
    pub weight_x: Rational,
    pub weight_y: Rational,
    pub step: Option<Rational>,
    pub start_outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub targets: Vec<Constraint>,
    pub already_satisfied: bool,
    pub best: Option<FlipCandidate2D>,
    pub candidates: Vec<FlipCandidate2D>,
}

#[allow(clippy::too_many_arguments)]
fn snap_actionable_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    start_at: Point2D,
    exact_at: Point2D,
    weight_x: Rational,
    weight_y: Rational,
    step: Rational,
    state: &StateInput,
    targets: &[Constraint],
    node_list: &[String],
) -> Result<Option<ActionableFlip2D>, CoreError> {
    let kx = floor_div_rat(exact_at.x, step)?;
    let ky = floor_div_rat(exact_at.y, step)?;
    let mut xs: Vec<Rational> = Vec::new();
    for dk in -2i128..=2i128 {
        if let Some(k) = kx.checked_add(dk) {
            let v = Rational::from_int(k).checked_mul(step)?;
            if v >= x_lo && v <= x_hi && !xs.contains(&v) {
                xs.push(v);
            }
        }
    }
    if start_at.x >= x_lo && start_at.x <= x_hi && !xs.contains(&start_at.x) {
        xs.push(start_at.x);
    }
    let mut ys: Vec<Rational> = Vec::new();
    for dk in -2i128..=2i128 {
        if let Some(k) = ky.checked_add(dk) {
            let v = Rational::from_int(k).checked_mul(step)?;
            if v >= y_lo && v <= y_hi && !ys.contains(&v) {
                ys.push(v);
            }
        }
    }
    if start_at.y >= y_lo && start_at.y <= y_hi && !ys.contains(&start_at.y) {
        ys.push(start_at.y);
    }

    let mut best: Option<ActionableFlip2D> = None;
    for &x in &xs {
        for &y in &ys {
            let pt = Point2D { x, y };
            let mut st = state.clone();
            st.params.insert(axis_x.to_string(), Some(x));
            st.params.insert(axis_y.to_string(), Some(y));
            let ev = eval_point(graph, &st, None, node_list)?;
            let ok = targets.iter().all(|c| {
                ev.outputs
                    .get(c.node_id())
                    .is_some_and(|val| c.satisfied_by_scalar(val))
            });
            if !ok {
                continue;
            }
            let dx = x.checked_sub(start_at.x)?;
            let dy = y.checked_sub(start_at.y)?;
            let dist = weight_x
                .checked_mul(dx.checked_abs()?)?
                .checked_add(weight_y.checked_mul(dy.checked_abs()?)?)?;
            let take = match &best {
                None => true,
                Some(prev) => {
                    dist < prev.weighted_l1_distance
                        || (dist == prev.weighted_l1_distance && pt < prev.target_at)
                }
            };
            if take {
                best = Some(ActionableFlip2D {
                    step,
                    target_at: pt,
                    delta_x: dx,
                    delta_y: dy,
                    weighted_l1_distance: dist,
                    outputs_at_target: ev.outputs,
                });
            }
        }
    }
    Ok(best)
}

/// Exact minimal-perturbation 2D counterfactual under weighted L1 distance
/// `wx * |x - x0| + wy * |y - y0|` by partitioning every feasible convex cell
/// across the 4 exact quadrants of `(x0, y0)`.
#[allow(clippy::too_many_arguments)]
pub fn flip_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    start_at: Point2D,
    weight_x: Rational,
    weight_y: Rational,
    state: &StateInput,
    targets: &[Constraint],
    extra_outputs: &[String],
    max_cells: usize,
    step: Option<Rational>,
) -> Result<FlipReport2D, CoreError> {
    if targets.is_empty() {
        return Err(CoreError::InvalidInput(
            "flip2d requires at least one --target constraint".to_string(),
        ));
    }
    if !weight_x.is_positive() || !weight_y.is_positive() {
        return Err(CoreError::InvalidInput(
            "flip2d axis weights must be strictly positive".to_string(),
        ));
    }
    if let Some(s) = step {
        if !s.is_positive() {
            return Err(CoreError::InvalidInput(format!(
                "flip2d --step must be strictly positive, got {}",
                s
            )));
        }
    }

    let mut req_nodes: BTreeSet<String> = BTreeSet::new();
    for c in targets {
        req_nodes.insert(c.node_id().to_string());
    }
    for o in extra_outputs {
        req_nodes.insert(o.clone());
    }
    let node_list: Vec<String> = req_nodes.into_iter().collect();

    let mut st_start = state.clone();
    st_start.params.insert(axis_x.to_string(), Some(start_at.x));
    st_start.params.insert(axis_y.to_string(), Some(start_at.y));
    let start_eval = eval_point(graph, &st_start, None, &node_list)?;
    let already_satisfied = targets.iter().all(|c| {
        start_eval
            .outputs
            .get(c.node_id())
            .is_some_and(|v| c.satisfied_by_scalar(v))
    });

    let atlas = discretize_2d(
        graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, state, &node_list, max_cells,
    )?;

    let mut candidates = Vec::new();
    let neg_one = Rational::from_int(-1);

    for reg in &atlas.regimes {
        let mut verts = reg.polygon.vertices.clone();
        let mut ok = true;
        for c in targets {
            let cell_out = &reg.outputs[c.node_id()].formula;
            match (c, cell_out) {
                (Constraint::SymEq { sym, .. }, Outcome::Determined(CellFormula2D::Sym(s))) => {
                    if s != sym {
                        ok = false;
                        break;
                    }
                }
                (Constraint::HasTag { tag, .. }, Outcome::Determined(CellFormula2D::Set(set))) => {
                    if !set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::LacksTag { tag, .. },
                    Outcome::Determined(CellFormula2D::Set(set)),
                ) => {
                    if set.contains(tag) {
                        ok = false;
                        break;
                    }
                }
                (
                    Constraint::NumGe { .. }
                    | Constraint::NumLe { .. }
                    | Constraint::NumGt { .. }
                    | Constraint::NumLt { .. }
                    | Constraint::NumEq { .. },
                    Outcome::Determined(CellFormula2D::Num(aff)),
                ) => {
                    let (next_v, _) = clip_vertices_affine2d(&verts, *aff, c)?;
                    if next_v.is_empty() {
                        ok = false;
                        break;
                    }
                    verts = next_v;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || verts.is_empty() {
            continue;
        }

        // Partition `verts` into the 4 quadrants around `start_at = (x0, y0)` so weighted L1 is
        // strictly affine on each piece -> exact minimum is attained at a quadrant vertex!
        let x_pos = clip_vertices_halfspace(
            &verts,
            Rational::ONE,
            Rational::ZERO,
            start_at.x.checked_neg()?,
        )?;
        let x_neg = clip_vertices_halfspace(&verts, neg_one, Rational::ZERO, start_at.x)?;
        let mut cand_pts: Vec<Point2D> = Vec::new();
        for half in [x_pos, x_neg] {
            if half.is_empty() {
                continue;
            }
            let q_pos = clip_vertices_halfspace(
                &half,
                Rational::ZERO,
                Rational::ONE,
                start_at.y.checked_neg()?,
            )?;
            let q_neg = clip_vertices_halfspace(&half, Rational::ZERO, neg_one, start_at.y)?;
            cand_pts.extend(q_pos);
            cand_pts.extend(q_neg);
        }
        let cand_pts = dedup_points(cand_pts);
        if cand_pts.is_empty() {
            continue;
        }

        let mut best_cell: Option<FlipCandidate2D> = None;
        for pt in cand_pts {
            let dx = pt.x.checked_sub(start_at.x)?;
            let dy = pt.y.checked_sub(start_at.y)?;
            let dist = weight_x
                .checked_mul(dx.checked_abs()?)?
                .checked_add(weight_y.checked_mul(dy.checked_abs()?)?)?;

            let mut st_t = state.clone();
            st_t.params.insert(axis_x.to_string(), Some(pt.x));
            st_t.params.insert(axis_y.to_string(), Some(pt.y));
            let eval_t = eval_point(graph, &st_t, None, &node_list)?;
            let attained = targets.iter().all(|c| {
                eval_t
                    .outputs
                    .get(c.node_id())
                    .is_some_and(|v| c.satisfied_by_scalar(v))
            });
            let outputs_at_target = if attained {
                eval_t.outputs
            } else {
                let mut m = BTreeMap::new();
                for oid in &node_list {
                    let v = match &reg.outputs[oid].formula {
                        Outcome::Determined(f) => Outcome::Determined(f.eval_at(pt)?),
                        Outcome::Unresolved(u) => Outcome::Unresolved(u.clone()),
                        Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
                    };
                    m.insert(oid.clone(), v);
                }
                m
            };

            let cand = FlipCandidate2D {
                regime_index: reg.index,
                target_at: pt,
                delta_x: dx,
                delta_y: dy,
                weighted_l1_distance: dist,
                attained,
                actionable: None,
                outputs_at_target,
                active_branches: reg.active_branches.clone(),
                citations: reg.citations.clone(),
            };
            let take = match &best_cell {
                None => true,
                Some(prev) => {
                    cand.weighted_l1_distance < prev.weighted_l1_distance
                        || (cand.weighted_l1_distance == prev.weighted_l1_distance
                            && cand.attained
                            && !prev.attained)
                        || (cand.weighted_l1_distance == prev.weighted_l1_distance
                            && cand.attained == prev.attained
                            && cand.target_at < prev.target_at)
                }
            };
            if take {
                best_cell = Some(cand);
            }
        }
        if let Some(mut c) = best_cell {
            if let Some(s) = step {
                c.actionable = snap_actionable_2d(
                    graph,
                    axis_x,
                    x_lo,
                    x_hi,
                    axis_y,
                    y_lo,
                    y_hi,
                    start_at,
                    c.target_at,
                    weight_x,
                    weight_y,
                    s,
                    state,
                    targets,
                    &node_list,
                )?;
            }
            candidates.push(c);
        }
    }

    candidates.sort_by(|a, b| {
        a.weighted_l1_distance
            .cmp(&b.weighted_l1_distance)
            .then_with(|| b.attained.cmp(&a.attained))
            .then_with(|| a.target_at.cmp(&b.target_at))
    });
    let best = candidates.first().cloned();

    Ok(FlipReport2D {
        graph_id: graph.id.clone(),
        axis_x: axis_x.to_string(),
        x_lo,
        x_hi,
        axis_y: axis_y.to_string(),
        y_lo,
        y_hi,
        start_at,
        weight_x,
        weight_y,
        step,
        start_outputs: start_eval.outputs,
        targets: targets.to_vec(),
        already_satisfied,
        best,
        candidates,
    })
}

// --- Multi-Period / Multi-Graph 1D Transition Diff ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTransition {
    NumDelta {
        formula_a: Affine,
        formula_b: Affine,
        delta_formula: Affine,
        delta_at_lo: Rational,
        delta_at_hi: Rational,
        changed: bool,
    },
    SymTransition {
        from: String,
        to: String,
        flipped: bool,
    },
    SetTransition {
        from: BTreeSet<String>,
        to: BTreeSet<String>,
        added: BTreeSet<String>,
        removed: BTreeSet<String>,
        changed: bool,
    },
    StatusChange {
        from: Outcome<CellFormula>,
        to: Outcome<CellFormula>,
        changed: bool,
    },
}

impl OutputTransition {
    pub fn is_changed(&self) -> bool {
        match self {
            OutputTransition::NumDelta { changed, .. }
            | OutputTransition::SetTransition { changed, .. }
            | OutputTransition::StatusChange { changed, .. } => *changed,
            OutputTransition::SymTransition { flipped, .. } => *flipped,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionSegment {
    pub index: usize,
    pub interval: Interval,
    pub regime_a: usize,
    pub regime_b: usize,
    pub outputs: BTreeMap<String, OutputTransition>,
    pub any_change: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaxDivergence {
    pub output: String,
    pub at: Rational,
    pub delta: Rational,
    pub abs_delta: Rational,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionReport1D {
    pub graph_a_id: String,
    pub graph_b_id: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub outputs: Vec<String>,
    pub segments: Vec<TransitionSegment>,
    pub changed_segments: usize,
    pub changed_domain_fraction: Rational,
    pub max_numeric_divergences: BTreeMap<String, MaxDivergence>,
    pub sym_flip_fractions: BTreeMap<String, Rational>,
}

/// Exact common-refinement comparison between two formula graphs (e.g., Year 1 vs Year 2 tax
/// schedules, or policy v1 vs policy v2 categorization rules) along a shared sweep axis.
#[allow(clippy::too_many_arguments)]
pub fn transition_1d(
    graph_a: &FormulaGraph,
    graph_b: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    state_a: &StateInput,
    state_b: &StateInput,
    requested_outputs: &[String],
) -> Result<TransitionReport1D, CoreError> {
    let out_ids = if requested_outputs.is_empty() {
        let a_ids = select_outputs(graph_a, &[])?;
        let b_set: BTreeSet<String> = graph_b.nodes.iter().map(|n| n.id.clone()).collect();
        let common: Vec<String> = a_ids.into_iter().filter(|id| b_set.contains(id)).collect();
        if common.is_empty() {
            return Err(CoreError::InvalidInput(
                "graphs share no common output node ids; specify --output explicitly".to_string(),
            ));
        }
        common
    } else {
        for o in requested_outputs {
            if graph_a.node_def(o).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "output '{}' not found in graph A ('{}')",
                    o, graph_a.id
                )));
            }
            if graph_b.node_def(o).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "output '{}' not found in graph B ('{}')",
                    o, graph_b.id
                )));
            }
        }
        requested_outputs.to_vec()
    };

    let atlas_a = discretize_1d(graph_a, axis, lo, hi, state_a, &out_ids)?;
    let atlas_b = discretize_1d(graph_b, axis, lo, hi, state_b, &out_ids)?;

    // Build exact common partition over union of sorted endpoints (points + open intervals),
    // then coalesce adjacent identical joint pieces.
    let mut pts: BTreeSet<Rational> = BTreeSet::new();
    pts.insert(lo);
    pts.insert(hi);
    for r in &atlas_a.regimes {
        pts.insert(r.interval.lo);
        pts.insert(r.interval.hi);
    }
    for r in &atlas_b.regimes {
        pts.insert(r.interval.lo);
        pts.insert(r.interval.hi);
    }
    let sorted: Vec<Rational> = pts.into_iter().collect();

    let mut pieces: Vec<Interval> = Vec::new();
    for (idx, &p) in sorted.iter().enumerate() {
        pieces.push(Interval::point(p));
        if idx + 1 < sorted.len() {
            pieces.push(Interval::open(p, sorted[idx + 1]));
        }
    }

    let advance_regime =
        |regimes: &[crate::engine::Regime], intv: Interval, cursor: &mut usize| -> Option<usize> {
            if intv.is_point() {
                while *cursor < regimes.len() {
                    let iv = regimes[*cursor].interval;
                    if iv.hi < intv.lo || (iv.hi == intv.lo && !iv.hi_inc) {
                        *cursor += 1;
                    } else {
                        break;
                    }
                }
                if regimes
                    .get(*cursor)
                    .is_some_and(|r| r.interval.contains(intv.lo))
                {
                    Some(*cursor)
                } else {
                    None
                }
            } else {
                while *cursor < regimes.len() && regimes[*cursor].interval.hi <= intv.lo {
                    *cursor += 1;
                }
                if regimes
                    .get(*cursor)
                    .is_some_and(|r| r.interval.covers_open(intv.lo, intv.hi))
                {
                    Some(*cursor)
                } else {
                    None
                }
            }
        };

    let mut cur_a = 0usize;
    let mut cur_b = 0usize;
    let mut raw_segs: Vec<TransitionSegment> = Vec::new();
    for intv in pieces {
        let ra_idx = advance_regime(&atlas_a.regimes, intv, &mut cur_a)
            .ok_or_else(|| CoreError::Internal(format!("uncovered piece {} in graph A", intv)))?;
        let rb_idx = advance_regime(&atlas_b.regimes, intv, &mut cur_b)
            .ok_or_else(|| CoreError::Internal(format!("uncovered piece {} in graph B", intv)))?;
        let ra = &atlas_a.regimes[ra_idx];
        let rb = &atlas_b.regimes[rb_idx];

        let mut outputs = BTreeMap::new();
        let mut any_change = false;
        for oid in &out_ids {
            let fa = &ra.outputs[oid].formula;
            let fb = &rb.outputs[oid].formula;
            let tr = match (fa, fb) {
                (
                    Outcome::Determined(CellFormula::Num(aa)),
                    Outcome::Determined(CellFormula::Num(ab)),
                ) => {
                    let df = ab.checked_sub(*aa)?;
                    let d_lo = df.eval(intv.lo)?;
                    let d_hi = df.eval(intv.hi)?;
                    let changed = !(d_lo.is_zero() && d_hi.is_zero() && df.slope.is_zero());
                    OutputTransition::NumDelta {
                        formula_a: *aa,
                        formula_b: *ab,
                        delta_formula: df,
                        delta_at_lo: d_lo,
                        delta_at_hi: d_hi,
                        changed,
                    }
                }
                (
                    Outcome::Determined(CellFormula::Sym(sa)),
                    Outcome::Determined(CellFormula::Sym(sb)),
                ) => OutputTransition::SymTransition {
                    from: sa.clone(),
                    to: sb.clone(),
                    flipped: sa != sb,
                },
                (
                    Outcome::Determined(CellFormula::Set(sa)),
                    Outcome::Determined(CellFormula::Set(sb)),
                ) => {
                    let added: BTreeSet<String> = sb.difference(sa).cloned().collect();
                    let removed: BTreeSet<String> = sa.difference(sb).cloned().collect();
                    let changed = !added.is_empty() || !removed.is_empty();
                    OutputTransition::SetTransition {
                        from: sa.clone(),
                        to: sb.clone(),
                        added,
                        removed,
                        changed,
                    }
                }
                _ => OutputTransition::StatusChange {
                    from: fa.clone(),
                    to: fb.clone(),
                    changed: fa != fb,
                },
            };
            if tr.is_changed() {
                any_change = true;
            }
            outputs.insert(oid.clone(), tr);
        }

        // Coalesce adjacent pieces with identical `(regime_a, regime_b)` and identical transition payloads.
        if let Some(prev) = raw_segs.last_mut() {
            let same_payload = prev.regime_a == ra_idx
                && prev.regime_b == rb_idx
                && prev.outputs.iter().all(|(k, v)| match (v, &outputs[k]) {
                    (
                        OutputTransition::NumDelta {
                            formula_a: a1,
                            formula_b: b1,
                            ..
                        },
                        OutputTransition::NumDelta {
                            formula_a: a2,
                            formula_b: b2,
                            ..
                        },
                    ) => a1 == a2 && b1 == b2,
                    (x, y) => x == y,
                });
            let touches = prev.interval.hi == intv.lo && (prev.interval.hi_inc || intv.lo_inc);
            if same_payload && touches {
                prev.interval.hi = intv.hi;
                prev.interval.hi_inc = intv.hi_inc;
                // Refresh numeric `delta_at_hi` after merge.
                for tr in prev.outputs.values_mut() {
                    if let OutputTransition::NumDelta {
                        delta_formula,
                        delta_at_hi,
                        ..
                    } = tr
                    {
                        *delta_at_hi = delta_formula.eval(prev.interval.hi)?;
                    }
                }
                continue;
            }
        }

        raw_segs.push(TransitionSegment {
            index: 0,
            interval: intv,
            regime_a: ra_idx,
            regime_b: rb_idx,
            outputs,
            any_change,
        });
    }

    let total_width = hi.checked_sub(lo)?;
    let mut changed_width = Rational::ZERO;
    let mut changed_segments = 0usize;
    let mut max_numeric_divergences: BTreeMap<String, MaxDivergence> = BTreeMap::new();
    let mut sym_flip_widths: BTreeMap<String, Rational> = BTreeMap::new();

    for (i, seg) in raw_segs.iter_mut().enumerate() {
        seg.index = i;
        let width = seg.interval.hi.checked_sub(seg.interval.lo)?;
        if seg.any_change {
            changed_segments += 1;
            changed_width = changed_width.checked_add(width)?;
        }
        for (oid, tr) in &seg.outputs {
            match tr {
                OutputTransition::NumDelta {
                    delta_at_lo,
                    delta_at_hi,
                    ..
                } => {
                    for (pt, d) in [
                        (seg.interval.lo, *delta_at_lo),
                        (seg.interval.hi, *delta_at_hi),
                    ] {
                        let abs_d = d.checked_abs()?;
                        let replace = match max_numeric_divergences.get(oid) {
                            None => true,
                            Some(prev) => abs_d > prev.abs_delta,
                        };
                        if replace {
                            max_numeric_divergences.insert(
                                oid.clone(),
                                MaxDivergence {
                                    output: oid.clone(),
                                    at: pt,
                                    delta: d,
                                    abs_delta: abs_d,
                                },
                            );
                        }
                    }
                }
                OutputTransition::SymTransition { flipped, .. } => {
                    let entry = sym_flip_widths.entry(oid.clone()).or_insert(Rational::ZERO);
                    if *flipped {
                        *entry = entry.checked_add(width)?;
                    }
                }
                _ => {}
            }
        }
    }

    let changed_domain_fraction = if total_width.is_zero() {
        if changed_segments > 0 {
            Rational::ONE
        } else {
            Rational::ZERO
        }
    } else {
        changed_width.checked_div(total_width)?
    };

    let mut sym_flip_fractions = BTreeMap::new();
    for (oid, w) in sym_flip_widths {
        let frac = if total_width.is_zero() {
            if w.is_positive() {
                Rational::ONE
            } else {
                Rational::ZERO
            }
        } else {
            w.checked_div(total_width)?
        };
        sym_flip_fractions.insert(oid, frac);
    }

    Ok(TransitionReport1D {
        graph_a_id: graph_a.id.clone(),
        graph_b_id: graph_b.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        outputs: out_ids,
        segments: raw_segs,
        changed_segments,
        changed_domain_fraction,
        max_numeric_divergences,
        sym_flip_fractions,
    })
}
