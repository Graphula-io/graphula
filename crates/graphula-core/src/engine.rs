use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{Condition, Expr, FormulaGraph, Outcome, Rational};

use crate::pwa::{
    pwa_add, pwa_bool_and, pwa_bool_not, pwa_bool_or, pwa_brackets, pwa_cmp, pwa_linear_phaseout,
    pwa_minmax, pwa_mul, pwa_scale, pwa_sub, pwa_when, refine_outputs, Affine, CellVal, CoreError,
    Interval, Pwa, PwaBool, PwaNum,
};

#[derive(Debug, Clone, Default)]
pub struct StateInput {
    pub circumstances: BTreeMap<String, String>,
    /// `Some(r)` = explicit rational value, `None` = explicitly omitted (exercises `Unresolved`).
    pub params: BTreeMap<String, Option<Rational>>,
}

impl StateInput {
    pub fn resolve_circumstances(
        &self,
        graph: &FormulaGraph,
    ) -> Result<BTreeMap<String, String>, CoreError> {
        let mut resolved = BTreeMap::new();
        for c in &graph.circumstances {
            if let Some(val) = self.circumstances.get(&c.name) {
                if !c.values.contains(val) {
                    return Err(CoreError::InvalidInput(format!(
                        "circumstance '{}' value '{}' is not in declared domain {:?}",
                        c.name, val, c.values
                    )));
                }
                resolved.insert(c.name.clone(), val.clone());
            } else if let Some(def) = &c.default {
                resolved.insert(c.name.clone(), def.clone());
            } else {
                return Err(CoreError::InvalidInput(format!(
                    "missing required circumstance '{}' (no default declared)",
                    c.name
                )));
            }
        }
        for key in self.circumstances.keys() {
            if graph.circumstance_def(key).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            }
        }
        Ok(resolved)
    }

    pub fn resolve_params(
        &self,
        graph: &FormulaGraph,
        sweep_axis: Option<&str>,
    ) -> Result<BTreeMap<String, Option<Rational>>, CoreError> {
        let mut resolved = BTreeMap::new();
        for p in &graph.params {
            if sweep_axis == Some(p.name.as_str()) {
                continue;
            }
            if let Some(val) = self.params.get(&p.name) {
                resolved.insert(p.name.clone(), *val);
            } else {
                resolved.insert(p.name.clone(), p.default);
            }
        }
        for key in self.params.keys() {
            if graph.param_def(key).is_none() {
                return Err(CoreError::InvalidInput(format!("unknown param '{}'", key)));
            }
        }
        Ok(resolved)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegimeOutput {
    pub formula: Outcome<Affine>,
    pub at_lo: Outcome<Rational>,
    pub at_hi: Outcome<Rational>,
    pub marginal_slope: Option<Rational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regime {
    pub index: usize,
    pub interval: Interval,
    pub outputs: BTreeMap<String, RegimeOutput>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryKind {
    StatusChange,
    Cliff,
    Kink,
    RuleChange,
}

impl BoundaryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BoundaryKind::StatusChange => "status_change",
            BoundaryKind::Cliff => "cliff",
            BoundaryKind::Kink => "kink",
            BoundaryKind::RuleChange => "rule_change",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boundary {
    pub at: Rational,
    pub left_regime: usize,
    pub right_regime: usize,
    pub kind: BoundaryKind,
    pub value_jumps: BTreeMap<String, Rational>,
    pub slope_jumps: BTreeMap<String, Rational>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas {
    pub graph_id: String,
    pub axis: String,
    pub lo: Rational,
    pub hi: Rational,
    pub circumstances: BTreeMap<String, String>,
    pub fixed_params: BTreeMap<String, Option<Rational>>,
    pub regimes: Vec<Regime>,
    pub boundaries: Vec<Boundary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointEval {
    pub graph_id: String,
    pub circumstances: BTreeMap<String, String>,
    pub params: BTreeMap<String, Option<Rational>>,
    pub outputs: BTreeMap<String, Outcome<Rational>>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
    pub regime_interval: Option<Interval>,
    pub marginal_slopes: BTreeMap<String, Rational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliffProximity {
    pub at: Rational,
    pub active_regime: usize,
    pub regime_interval: Interval,
    pub nearest_lower: Option<(Rational, Boundary)>,
    pub nearest_upper: Option<(Rational, Boundary)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliffReport {
    pub atlas: Atlas,
    pub proximity: Option<CliffProximity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioDiff {
    pub graph_id: String,
    pub a: PointEval,
    pub b: PointEval,
    pub output_deltas: BTreeMap<String, Option<Rational>>,
    pub slope_deltas: BTreeMap<String, Rational>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
    pub added_citations: BTreeSet<String>,
    pub removed_citations: BTreeSet<String>,
}

struct EvalCtx<'a> {
    axis: &'a str,
    lo: Rational,
    hi: Rational,
    circumstances: &'a BTreeMap<String, String>,
    fixed_params: &'a BTreeMap<String, Option<Rational>>,
    node_values: BTreeMap<String, PwaNum>,
}

impl<'a> EvalCtx<'a> {
    fn eval_cond(&self, cond: &Condition) -> Result<PwaBool, CoreError> {
        match cond {
            Condition::Cmp { op, lhs, rhs } => {
                let l = self.eval_expr(lhs)?;
                let r = self.eval_expr(rhs)?;
                pwa_cmp(&l, *op, &r)
            }
            Condition::CircumstanceEq { name, value } => {
                let actual = self.circumstances.get(name).ok_or_else(|| {
                    CoreError::InvalidInput(format!("missing circumstance '{}'", name))
                })?;
                Pwa::constant_over(
                    self.lo,
                    self.hi,
                    CellVal::new(Outcome::Determined(actual == value)),
                )
            }
            Condition::CircumstanceIn { name, values } => {
                let actual = self.circumstances.get(name).ok_or_else(|| {
                    CoreError::InvalidInput(format!("missing circumstance '{}'", name))
                })?;
                Pwa::constant_over(
                    self.lo,
                    self.hi,
                    CellVal::new(Outcome::Determined(values.contains(actual))),
                )
            }
            Condition::ParamMissing(name) => {
                let missing = if name == self.axis {
                    false
                } else {
                    self.fixed_params.get(name).copied().flatten().is_none()
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(Outcome::Determined(missing)))
            }
            Condition::And(args) => {
                let mut acc = self.eval_cond(&args[0])?;
                for c in &args[1..] {
                    let next = self.eval_cond(c)?;
                    acc = pwa_bool_and(&acc, &next)?;
                }
                Ok(acc)
            }
            Condition::Or(args) => {
                let mut acc = self.eval_cond(&args[0])?;
                for c in &args[1..] {
                    let next = self.eval_cond(c)?;
                    acc = pwa_bool_or(&acc, &next)?;
                }
                Ok(acc)
            }
            Condition::Not(inner) => Ok(pwa_bool_not(&self.eval_cond(inner)?)),
        }
    }

    fn eval_expr(&self, expr: &Expr) -> Result<PwaNum, CoreError> {
        match expr {
            Expr::Const(r) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::Determined(Affine::constant(*r))),
            ),
            Expr::Param(name) => {
                if name == self.axis {
                    Pwa::constant_over(
                        self.lo,
                        self.hi,
                        CellVal::new(Outcome::Determined(Affine::identity())),
                    )
                } else {
                    match self.fixed_params.get(name).copied().flatten() {
                        Some(v) => Pwa::constant_over(
                            self.lo,
                            self.hi,
                            CellVal::new(Outcome::Determined(Affine::constant(v))),
                        ),
                        None => Pwa::constant_over(
                            self.lo,
                            self.hi,
                            CellVal::new(Outcome::Unresolved(name.clone())),
                        ),
                    }
                }
            }
            Expr::Ref(node_id) => self.node_values.get(node_id).cloned().ok_or_else(|| {
                CoreError::Internal(format!("node '{}' evaluated before definition", node_id))
            }),
            Expr::Add(a, b) => pwa_add(&self.eval_expr(a)?, &self.eval_expr(b)?),
            Expr::Sub(a, b) => pwa_sub(&self.eval_expr(a)?, &self.eval_expr(b)?),
            Expr::Scale { factor, expr } => pwa_scale(*factor, &self.eval_expr(expr)?),
            Expr::Mul(a, b) => pwa_mul(&self.eval_expr(a)?, &self.eval_expr(b)?),
            Expr::Min(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    acc = pwa_minmax(&acc, &self.eval_expr(e)?, true)?;
                }
                Ok(acc)
            }
            Expr::Max(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    acc = pwa_minmax(&acc, &self.eval_expr(e)?, false)?;
                }
                Ok(acc)
            }
            Expr::Clamp { expr, min, max } => {
                let val = self.eval_expr(expr)?;
                let min_p = Pwa::constant_over(
                    self.lo,
                    self.hi,
                    CellVal::new(Outcome::Determined(Affine::constant(*min))),
                )?;
                let max_p = Pwa::constant_over(
                    self.lo,
                    self.hi,
                    CellVal::new(Outcome::Determined(Affine::constant(*max))),
                )?;
                let floored = pwa_minmax(&val, &min_p, false)?;
                pwa_minmax(&floored, &max_p, true)
            }
            Expr::When {
                label,
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.eval_cond(cond)?;
                let t = self.eval_expr(then_expr)?;
                let e = self.eval_expr(else_expr)?;
                pwa_when(&c, label.as_deref(), &t, &e)
            }
            Expr::Brackets {
                label,
                input,
                tiers,
            } => {
                let inp = self.eval_expr(input)?;
                let mapped: Vec<(Option<Rational>, Rational, Option<String>)> = tiers
                    .iter()
                    .map(|t| (t.up_to, t.rate, t.label.clone()))
                    .collect();
                pwa_brackets(label.as_deref(), &inp, &mapped)
            }
            Expr::LinearPhaseout {
                label,
                base,
                metric,
                start,
                end,
            } => {
                let b = self.eval_expr(base)?;
                let m = self.eval_expr(metric)?;
                pwa_linear_phaseout(label.as_deref(), &b, &m, *start, *end)
            }
            Expr::Unresolved(missing) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::Unresolved(missing.clone())),
            ),
            Expr::OutsideScope(boundary) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::OutsideScope(boundary.clone())),
            ),
        }
    }
}

fn select_outputs(graph: &FormulaGraph, requested: &[String]) -> Result<Vec<String>, CoreError> {
    if requested.is_empty() {
        return Ok(vec![graph.nodes.last().unwrap().id.clone()]);
    }
    for id in requested {
        if graph.node_def(id).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "requested output node '{}' does not exist in graph '{}'",
                id, graph.id
            )));
        }
    }
    Ok(requested.to_vec())
}

/// Discretizes `graph` exactly over `[lo, hi]` along `axis` for one circumstance stratum.
pub fn discretize_1d(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    state: &StateInput,
    requested_outputs: &[String],
) -> Result<Atlas, CoreError> {
    if graph.param_def(axis).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "sweep axis '{}' is not a declared parameter of graph '{}'",
            axis, graph.id
        )));
    }
    if lo > hi {
        return Err(CoreError::InvalidRange(format!(
            "sweep min ({}) exceeds max ({})",
            lo, hi
        )));
    }
    let circumstances = state.resolve_circumstances(graph)?;
    let fixed_params = state.resolve_params(graph, Some(axis))?;
    let output_ids = select_outputs(graph, requested_outputs)?;

    let mut ctx = EvalCtx {
        axis,
        lo,
        hi,
        circumstances: &circumstances,
        fixed_params: &fixed_params,
        node_values: BTreeMap::new(),
    };

    for node in &graph.nodes {
        let mut pwa = ctx.eval_expr(&node.expr)?;
        if !node.citations.is_empty() {
            for seg in &mut pwa.segments {
                seg.value.citations.extend(node.citations.iter().cloned());
            }
            pwa = pwa.coalesce();
        }
        ctx.node_values.insert(node.id.clone(), pwa);
    }

    let mut selected_pwas = BTreeMap::new();
    for oid in &output_ids {
        selected_pwas.insert(oid.clone(), ctx.node_values.get(oid).unwrap().clone());
    }

    let refined = refine_outputs(lo, hi, &selected_pwas)?;
    let mut regimes = Vec::with_capacity(refined.len());
    for (idx, (interval, cell_map)) in refined.into_iter().enumerate() {
        let mut outputs = BTreeMap::new();
        let mut active_branches = BTreeSet::new();
        let mut citations = BTreeSet::new();
        for (oid, cell) in cell_map {
            active_branches.extend(cell.branches);
            citations.extend(cell.citations);
            let at_lo = cell.outcome.clone().try_map(|aff| aff.eval(interval.lo))?;
            let at_hi = cell.outcome.clone().try_map(|aff| aff.eval(interval.hi))?;
            let marginal_slope = match &cell.outcome {
                Outcome::Determined(aff) => Some(aff.slope),
                _ => None,
            };
            outputs.insert(
                oid,
                RegimeOutput {
                    formula: cell.outcome,
                    at_lo,
                    at_hi,
                    marginal_slope,
                },
            );
        }
        regimes.push(Regime {
            index: idx,
            interval,
            outputs,
            active_branches,
            citations,
        });
    }

    let mut boundaries = Vec::new();
    for pair in regimes.windows(2) {
        let left = &pair[0];
        let right = &pair[1];
        let at = left.interval.hi;
        let mut status_changed = false;
        let mut has_cliff = false;
        let mut has_kink = false;
        let mut value_jumps = BTreeMap::new();
        let mut slope_jumps = BTreeMap::new();

        for oid in &output_ids {
            let lo_out = &left.outputs[oid];
            let hi_out = &right.outputs[oid];
            if lo_out.formula.status_tag() != hi_out.formula.status_tag() {
                status_changed = true;
            }
            if let (Outcome::Determined(lf), Outcome::Determined(rf)) =
                (&lo_out.formula, &hi_out.formula)
            {
                let v_jump = rf.eval(at)?.checked_sub(lf.eval(at)?)?;
                let s_jump = rf.slope.checked_sub(lf.slope)?;
                if !v_jump.is_zero() {
                    has_cliff = true;
                    value_jumps.insert(oid.clone(), v_jump);
                }
                if !s_jump.is_zero() {
                    has_kink = true;
                    slope_jumps.insert(oid.clone(), s_jump);
                }
            }
        }

        let activated_branches: BTreeSet<String> = right
            .active_branches
            .difference(&left.active_branches)
            .cloned()
            .collect();
        let deactivated_branches: BTreeSet<String> = left
            .active_branches
            .difference(&right.active_branches)
            .cloned()
            .collect();

        let kind = if status_changed {
            BoundaryKind::StatusChange
        } else if has_cliff {
            BoundaryKind::Cliff
        } else if has_kink {
            BoundaryKind::Kink
        } else {
            BoundaryKind::RuleChange
        };

        boundaries.push(Boundary {
            at,
            left_regime: left.index,
            right_regime: right.index,
            kind,
            value_jumps,
            slope_jumps,
            activated_branches,
            deactivated_branches,
        });
    }

    Ok(Atlas {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        circumstances,
        fixed_params,
        regimes,
        boundaries,
    })
}

/// Evaluates a single concrete point state, optionally computing enclosing regime bounds & slopes
/// along an axis `[lo, hi]`.
pub fn eval_point(
    graph: &FormulaGraph,
    state: &StateInput,
    axis_window: Option<(&str, Rational, Rational)>,
    requested_outputs: &[String],
) -> Result<PointEval, CoreError> {
    let circumstances = state.resolve_circumstances(graph)?;
    let params = state.resolve_params(graph, None)?;
    let output_ids = select_outputs(graph, requested_outputs)?;

    if let Some((axis, lo, hi)) = axis_window {
        let axis_val = params.get(axis).copied().flatten().ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "eval with --axis '{}' requires a numeric value for param '{}'",
                axis, axis
            ))
        })?;
        if axis_val < lo || axis_val > hi {
            return Err(CoreError::InvalidRange(format!(
                "param '{}' value {} lies outside axis window [{}, {}]",
                axis, axis_val, lo, hi
            )));
        }
        let atlas = discretize_1d(graph, axis, lo, hi, state, &output_ids)?;
        let regime = atlas
            .regimes
            .iter()
            .find(|r| r.interval.contains(axis_val))
            .ok_or_else(|| {
                CoreError::Internal(format!("point {} not found in atlas regimes", axis_val))
            })?;
        let mut outputs = BTreeMap::new();
        let mut marginal_slopes = BTreeMap::new();
        for (oid, rout) in &regime.outputs {
            let val = rout.formula.clone().try_map(|aff| aff.eval(axis_val))?;
            outputs.insert(oid.clone(), val);
            if let Some(s) = rout.marginal_slope {
                marginal_slopes.insert(oid.clone(), s);
            }
        }
        return Ok(PointEval {
            graph_id: graph.id.clone(),
            circumstances,
            params,
            outputs,
            active_branches: regime.active_branches.clone(),
            citations: regime.citations.clone(),
            regime_interval: Some(regime.interval),
            marginal_slopes,
        });
    }

    // Pure point evaluation with a degenerate zero-width interval [0, 0] and no sweep axis.
    let mut ctx = EvalCtx {
        axis: "",
        lo: Rational::ZERO,
        hi: Rational::ZERO,
        circumstances: &circumstances,
        fixed_params: &params,
        node_values: BTreeMap::new(),
    };
    for node in &graph.nodes {
        let mut pwa = ctx.eval_expr(&node.expr)?;
        if !node.citations.is_empty() {
            for seg in &mut pwa.segments {
                seg.value.citations.extend(node.citations.iter().cloned());
            }
        }
        ctx.node_values.insert(node.id.clone(), pwa);
    }

    let mut outputs = BTreeMap::new();
    let mut active_branches = BTreeSet::new();
    let mut citations = BTreeSet::new();
    for oid in &output_ids {
        let seg = &ctx.node_values[oid].segments[0];
        active_branches.extend(seg.value.branches.iter().cloned());
        citations.extend(seg.value.citations.iter().cloned());
        let val = seg
            .value
            .outcome
            .clone()
            .try_map(|aff| aff.eval(Rational::ZERO))?;
        outputs.insert(oid.clone(), val);
    }

    Ok(PointEval {
        graph_id: graph.id.clone(),
        circumstances,
        params,
        outputs,
        active_branches,
        citations,
        regime_interval: None,
        marginal_slopes: BTreeMap::new(),
    })
}

pub fn analyze_cliffs(
    graph: &FormulaGraph,
    axis: &str,
    lo: Rational,
    hi: Rational,
    state: &StateInput,
    at: Option<Rational>,
    requested_outputs: &[String],
) -> Result<CliffReport, CoreError> {
    let atlas = discretize_1d(graph, axis, lo, hi, state, requested_outputs)?;
    let proximity = match at {
        None => None,
        Some(x) => {
            if x < lo || x > hi {
                return Err(CoreError::InvalidRange(format!(
                    "--at {} lies outside sweep range [{}, {}]",
                    x, lo, hi
                )));
            }
            let active = atlas
                .regimes
                .iter()
                .find(|r| r.interval.contains(x))
                .ok_or_else(|| CoreError::Internal(format!("--at {} not covered by atlas", x)))?;
            let nearest_lower = atlas
                .boundaries
                .iter()
                .filter(|b| b.at < x)
                .max_by_key(|b| b.at)
                .map(|b| (x.checked_sub(b.at), b.clone()));
            let nearest_lower = match nearest_lower {
                Some((Ok(dist), b)) => Some((dist, b)),
                Some((Err(e), _)) => return Err(CoreError::Rational(e)),
                None => None,
            };
            let nearest_upper = atlas
                .boundaries
                .iter()
                .filter(|b| b.at > x)
                .min_by_key(|b| b.at)
                .map(|b| (b.at.checked_sub(x), b.clone()));
            let nearest_upper = match nearest_upper {
                Some((Ok(dist), b)) => Some((dist, b)),
                Some((Err(e), _)) => return Err(CoreError::Rational(e)),
                None => None,
            };
            Some(CliffProximity {
                at: x,
                active_regime: active.index,
                regime_interval: active.interval,
                nearest_lower,
                nearest_upper,
            })
        }
    };
    Ok(CliffReport { atlas, proximity })
}

pub fn diff_scenarios(
    graph: &FormulaGraph,
    state_a: &StateInput,
    state_b: &StateInput,
    axis_window: Option<(&str, Rational, Rational)>,
    requested_outputs: &[String],
) -> Result<ScenarioDiff, CoreError> {
    let a = eval_point(graph, state_a, axis_window, requested_outputs)?;
    let b = eval_point(graph, state_b, axis_window, requested_outputs)?;

    let mut output_deltas = BTreeMap::new();
    for (oid, va) in &a.outputs {
        let vb = &b.outputs[oid];
        let delta = match (va, vb) {
            (Outcome::Determined(xa), Outcome::Determined(xb)) => Some(xb.checked_sub(*xa)?),
            _ => None,
        };
        output_deltas.insert(oid.clone(), delta);
    }

    let mut slope_deltas = BTreeMap::new();
    for (oid, sa) in &a.marginal_slopes {
        if let Some(sb) = b.marginal_slopes.get(oid) {
            slope_deltas.insert(oid.clone(), sb.checked_sub(*sa)?);
        }
    }

    let activated_branches = b
        .active_branches
        .difference(&a.active_branches)
        .cloned()
        .collect();
    let deactivated_branches = a
        .active_branches
        .difference(&b.active_branches)
        .cloned()
        .collect();
    let added_citations = b.citations.difference(&a.citations).cloned().collect();
    let removed_citations = a.citations.difference(&b.citations).cloned().collect();

    Ok(ScenarioDiff {
        graph_id: graph.id.clone(),
        a,
        b,
        output_deltas,
        slope_deltas,
        activated_branches,
        deactivated_branches,
        added_citations,
        removed_citations,
    })
}
