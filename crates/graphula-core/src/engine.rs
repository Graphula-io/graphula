use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{CircumstanceKind, Condition, Expr, FormulaGraph, Outcome, Rational};
#[cfg(test)]
use graphula_ir::{CmpOp, MatchCase};

use crate::plan::{EvalPlan, EvalScratch};
#[cfg(test)]
use crate::pwa::settle_owned;
use crate::pwa::{
    first_refusal, is_refusal, prunes, pwa_add, pwa_bool_and, pwa_bool_not, pwa_bool_or,
    pwa_brackets, pwa_cmp, pwa_has_tag, pwa_linear_phaseout, pwa_minmax, pwa_mul, pwa_num_to_val,
    pwa_scale, pwa_set_diff, pwa_set_union, pwa_sub, pwa_sym_pred, pwa_tag_if, pwa_val_as_num,
    pwa_when_val, refine_outputs, Affine, CellFormula, CellVal, CoreError, Interval, Pwa, PwaBool,
    PwaVal, ScalarValue,
};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateInput {
    pub circumstances: BTreeMap<String, String>,
    /// Multi-select set-valued circumstance inputs (`kind: "set"`).
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    /// `Some(r)` = explicit rational value, `None` = explicitly omitted (exercises `Unresolved`).
    pub params: BTreeMap<String, Option<Rational>>,
    /// Circumstances explicitly marked missing (`null` in JSON/JSONL or `--circumstance k=missing`),
    /// which evaluate `circumstance_eq` / `circumstance_in` / `set_*` to `Outcome::Unresolved(name)`.
    pub missing_circumstances: BTreeSet<String>,
    /// When true, omitted params (except active sweep axes) and omitted circumstances resolve
    /// to `Outcome::Unresolved(name)` instead of falling back to declared `default` values.
    pub strict_missing: bool,
}

pub(crate) struct ResolvedInputs {
    pub(crate) circumstances: BTreeMap<String, Option<String>>,
    pub(crate) set_circumstances: BTreeMap<String, Option<BTreeSet<String>>>,
    pub(crate) params: BTreeMap<String, Option<Rational>>,
    pub(crate) defaulted: BTreeSet<String>,
}

type SplitCircumstances = (
    BTreeMap<String, String>,
    BTreeMap<String, BTreeSet<String>>,
    BTreeSet<String>,
);

impl ResolvedInputs {
    pub(crate) fn split_circumstances(&self) -> SplitCircumstances {
        let mut present = BTreeMap::new();
        let mut present_sets = BTreeMap::new();
        let mut missing = BTreeSet::new();
        for (k, v) in &self.circumstances {
            match v {
                Some(s) => {
                    present.insert(k.clone(), s.clone());
                }
                None => {
                    missing.insert(k.clone());
                }
            }
        }
        for (k, v) in &self.set_circumstances {
            match v {
                Some(set) => {
                    present_sets.insert(k.clone(), set.clone());
                }
                None => {
                    missing.insert(k.clone());
                }
            }
        }
        (present, present_sets, missing)
    }
}

impl StateInput {
    #[allow(clippy::type_complexity)]
    fn resolve_circumstances_inner(
        &self,
        graph: &FormulaGraph,
        defaulted: &mut BTreeSet<String>,
    ) -> Result<
        (
            BTreeMap<String, Option<String>>,
            BTreeMap<String, Option<BTreeSet<String>>>,
        ),
        CoreError,
    > {
        for key in self.circumstances.keys() {
            let Some(cdef) = graph.circumstance_def(key) else {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            };
            if cdef.kind != CircumstanceKind::Scalar {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' is set-valued; pass a list of values, not a scalar string",
                    key
                )));
            }
        }
        for key in self.set_circumstances.keys() {
            let Some(cdef) = graph.circumstance_def(key) else {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            };
            if cdef.kind != CircumstanceKind::Set {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' is scalar-valued; pass a single string, not a list",
                    key
                )));
            }
            if self.circumstances.contains_key(key) {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' cannot be supplied as both scalar and set",
                    key
                )));
            }
        }
        for key in &self.missing_circumstances {
            if graph.circumstance_def(key).is_none() {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            }
            if self.circumstances.contains_key(key) || self.set_circumstances.contains_key(key) {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' cannot be both set and marked missing",
                    key
                )));
            }
        }

        let mut circumstances = BTreeMap::new();
        let mut set_circumstances = BTreeMap::new();
        for c in &graph.circumstances {
            match c.kind {
                CircumstanceKind::Scalar => {
                    if self.missing_circumstances.contains(&c.name) {
                        circumstances.insert(c.name.clone(), None);
                    } else if let Some(val) = self.circumstances.get(&c.name) {
                        if !c.values.contains(val) {
                            return Err(CoreError::InvalidInput(format!(
                                "circumstance '{}' value '{}' is not in declared domain {:?}",
                                c.name, val, c.values
                            )));
                        }
                        circumstances.insert(c.name.clone(), Some(val.clone()));
                    } else if self.strict_missing {
                        circumstances.insert(c.name.clone(), None);
                    } else if let Some(def) = &c.default {
                        circumstances.insert(c.name.clone(), Some(def.clone()));
                        defaulted.insert(c.name.clone());
                    } else {
                        return Err(CoreError::InvalidInput(format!(
                            "missing required circumstance '{}' (no default declared)",
                            c.name
                        )));
                    }
                }
                CircumstanceKind::Set => {
                    if self.missing_circumstances.contains(&c.name) {
                        set_circumstances.insert(c.name.clone(), None);
                    } else if let Some(vals) = self.set_circumstances.get(&c.name) {
                        for val in vals {
                            if !c.values.contains(val) {
                                return Err(CoreError::InvalidInput(format!(
                                    "set circumstance '{}' member '{}' is not in declared universe {:?}",
                                    c.name, val, c.values
                                )));
                            }
                        }
                        set_circumstances.insert(c.name.clone(), Some(vals.clone()));
                    } else if self.strict_missing {
                        set_circumstances.insert(c.name.clone(), None);
                    } else if let Some(def) = &c.default_set {
                        set_circumstances.insert(c.name.clone(), Some(def.clone()));
                        defaulted.insert(c.name.clone());
                    } else {
                        return Err(CoreError::InvalidInput(format!(
                            "missing required set circumstance '{}' (no default declared)",
                            c.name
                        )));
                    }
                }
            }
        }
        Ok((circumstances, set_circumstances))
    }

    fn resolve_params_inner(
        &self,
        graph: &FormulaGraph,
        excluded_params: &[&str],
        defaulted: &mut BTreeSet<String>,
    ) -> Result<BTreeMap<String, Option<Rational>>, CoreError> {
        for key in self.params.keys() {
            if graph.param_def(key).is_none() {
                return Err(CoreError::InvalidInput(format!("unknown param '{}'", key)));
            }
        }

        let mut params = BTreeMap::new();
        for p in &graph.params {
            if excluded_params.contains(&p.name.as_str()) {
                continue;
            }
            if let Some(val) = self.params.get(&p.name) {
                params.insert(p.name.clone(), *val);
            } else if self.strict_missing {
                params.insert(p.name.clone(), None);
            } else if let Some(def) = p.default {
                params.insert(p.name.clone(), Some(def));
                defaulted.insert(p.name.clone());
            } else {
                params.insert(p.name.clone(), None);
            }
        }
        Ok(params)
    }

    pub(crate) fn resolve_inputs(
        &self,
        graph: &FormulaGraph,
        excluded_params: &[&str],
    ) -> Result<ResolvedInputs, CoreError> {
        let mut defaulted = BTreeSet::new();
        let (circumstances, set_circumstances) =
            self.resolve_circumstances_inner(graph, &mut defaulted)?;
        let params = self.resolve_params_inner(graph, excluded_params, &mut defaulted)?;
        Ok(ResolvedInputs {
            circumstances,
            set_circumstances,
            params,
            defaulted,
        })
    }

    /// Resolves all declared scalar circumstances to concrete string values, failing closed if any
    /// scalar circumstance is marked missing or omitted under `strict_missing`. Set-valued
    /// circumstances are not returned by this scalar-only helper.
    pub fn resolve_circumstances(
        &self,
        graph: &FormulaGraph,
    ) -> Result<BTreeMap<String, String>, CoreError> {
        let mut defaulted = BTreeSet::new();
        let (resolved, _) = self.resolve_circumstances_inner(graph, &mut defaulted)?;
        let mut out = BTreeMap::new();
        for (k, v) in resolved {
            match v {
                Some(s) => {
                    out.insert(k, s);
                }
                None => {
                    return Err(CoreError::InvalidInput(format!(
                        "circumstance '{}' is missing (unresolved)",
                        k
                    )))
                }
            }
        }
        Ok(out)
    }

    /// Resolves all declared params except `excluded` without consulting circumstances.
    pub fn resolve_params_excluding(
        &self,
        graph: &FormulaGraph,
        excluded: &[&str],
    ) -> Result<BTreeMap<String, Option<Rational>>, CoreError> {
        let mut defaulted = BTreeSet::new();
        self.resolve_params_inner(graph, excluded, &mut defaulted)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegimeOutput {
    pub formula: Outcome<CellFormula>,
    pub at_lo: Outcome<ScalarValue>,
    pub at_hi: Outcome<ScalarValue>,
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
    LabelFlip,
    Kink,
    RuleChange,
}

impl BoundaryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BoundaryKind::StatusChange => "status_change",
            BoundaryKind::Cliff => "cliff",
            BoundaryKind::LabelFlip => "label_flip",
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
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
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
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    pub missing_circumstances: BTreeSet<String>,
    pub fixed_params: BTreeMap<String, Option<Rational>>,
    pub defaulted: BTreeSet<String>,
    pub regimes: Vec<Regime>,
    pub boundaries: Vec<Boundary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointEval {
    pub graph_id: String,
    pub circumstances: BTreeMap<String, String>,
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    pub missing_circumstances: BTreeSet<String>,
    pub params: BTreeMap<String, Option<Rational>>,
    pub defaulted: BTreeSet<String>,
    pub outputs: BTreeMap<String, Outcome<ScalarValue>>,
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
    pub label_changes: BTreeMap<String, (String, String)>,
    pub tag_changes: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    pub slope_deltas: BTreeMap<String, Rational>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
    pub added_citations: BTreeSet<String>,
    pub removed_citations: BTreeSet<String>,
}

enum SweepBinding<'a> {
    SingleAxis(&'a str),
    Line(&'a BTreeMap<String, Affine>),
}

struct EvalCtx<'a> {
    binding: SweepBinding<'a>,
    lo: Rational,
    hi: Rational,
    circumstances: &'a BTreeMap<String, Option<String>>,
    set_circumstances: &'a BTreeMap<String, Option<BTreeSet<String>>>,
    fixed_params: &'a BTreeMap<String, Option<Rational>>,
    node_values: BTreeMap<String, PwaVal>,
}

fn has_true(b: &PwaBool) -> bool {
    b.segments
        .iter()
        .any(|s| matches!(s.value.outcome, Outcome::Determined(true)))
}

fn has_false(b: &PwaBool) -> bool {
    b.segments
        .iter()
        .any(|s| matches!(s.value.outcome, Outcome::Determined(false)))
}

impl<'a> EvalCtx<'a> {
    fn eval_cond(&self, cond: &Condition) -> Result<PwaBool, CoreError> {
        match cond {
            Condition::Cmp { op, lhs, rhs } => {
                let l = pwa_val_as_num(&self.eval_expr(lhs)?)?;
                let r = pwa_val_as_num(&self.eval_expr(rhs)?)?;
                pwa_cmp(&l, *op, &r)
            }
            Condition::SymEq { expr, value } => {
                let v = self.eval_expr(expr)?;
                pwa_sym_pred(&v, |s| s == value)
            }
            Condition::SymIn { expr, values } => {
                let v = self.eval_expr(expr)?;
                pwa_sym_pred(&v, |s| values.iter().any(|x| x == s))
            }
            Condition::HasTag { expr, tag } => {
                let v = self.eval_expr(expr)?;
                pwa_has_tag(&v, tag)
            }
            Condition::CircumstanceEq { name, value } => {
                let outcome = match self.circumstances.get(name) {
                    Some(Some(actual)) => Outcome::Determined(actual == value),
                    Some(None) => Outcome::Unresolved(name.clone()),
                    None => {
                        return Err(CoreError::InvalidInput(format!(
                            "missing circumstance '{}'",
                            name
                        )))
                    }
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(outcome))
            }
            Condition::CircumstanceIn { name, values } => {
                let outcome = match self.circumstances.get(name) {
                    Some(Some(actual)) => Outcome::Determined(values.contains(actual)),
                    Some(None) => Outcome::Unresolved(name.clone()),
                    None => {
                        return Err(CoreError::InvalidInput(format!(
                            "missing circumstance '{}'",
                            name
                        )))
                    }
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(outcome))
            }
            Condition::SetIntersects { name, values } => {
                let outcome = match self.set_circumstances.get(name) {
                    Some(Some(actual)) => {
                        Outcome::Determined(values.iter().any(|v| actual.contains(v)))
                    }
                    Some(None) => Outcome::Unresolved(name.clone()),
                    None => {
                        return Err(CoreError::InvalidInput(format!(
                            "missing set circumstance '{}'",
                            name
                        )))
                    }
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(outcome))
            }
            Condition::SetContains { name, values } => {
                let outcome = match self.set_circumstances.get(name) {
                    Some(Some(actual)) => {
                        Outcome::Determined(values.iter().all(|v| actual.contains(v)))
                    }
                    Some(None) => Outcome::Unresolved(name.clone()),
                    None => {
                        return Err(CoreError::InvalidInput(format!(
                            "missing set circumstance '{}'",
                            name
                        )))
                    }
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(outcome))
            }
            Condition::SetSubset { name, values } => {
                let outcome = match self.set_circumstances.get(name) {
                    Some(Some(actual)) => {
                        Outcome::Determined(actual.iter().all(|v| values.contains(v)))
                    }
                    Some(None) => Outcome::Unresolved(name.clone()),
                    None => {
                        return Err(CoreError::InvalidInput(format!(
                            "missing set circumstance '{}'",
                            name
                        )))
                    }
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(outcome))
            }
            Condition::ParamMissing(name) => {
                let is_bound = match self.binding {
                    SweepBinding::SingleAxis(axis) => name == axis,
                    SweepBinding::Line(line) => line.contains_key(name),
                };
                let missing = if is_bound {
                    false
                } else {
                    self.fixed_params.get(name).copied().flatten().is_none()
                };
                Pwa::constant_over(self.lo, self.hi, CellVal::new(Outcome::Determined(missing)))
            }
            Condition::And(args) => self.settle(args, false),
            Condition::Or(args) => self.settle(args, true),
            Condition::Not(inner) => Ok(pwa_bool_not(&self.eval_cond(inner)?)),
        }
    }

    /// An `and` (`settles` is `false`) or an `or` (`settles` is `true`) over all its operands,
    /// with the same result in whatever order they were written.
    ///
    /// An operand that settles the condition over the whole window and cites nothing prunes the
    /// others: they are not combined, and a refusal met in one of them is dropped. Otherwise
    /// every operand is combined, and a refusal in any of them is the result.
    fn settle(&self, args: &[Condition], settles: bool) -> Result<PwaBool, CoreError> {
        let mut values: Vec<PwaBool> = Vec::with_capacity(args.len());
        let mut refusals: Vec<CoreError> = Vec::new();
        for c in args {
            match self.eval_cond(c) {
                Ok(v) if v.segments.iter().all(|s| prunes(&s.value, settles)) => {
                    return Pwa::constant_over(
                        self.lo,
                        self.hi,
                        CellVal::new(Outcome::Determined(settles)),
                    );
                }
                Ok(v) => values.push(v),
                Err(e) if is_refusal(&e) => refusals.push(e),
                Err(e) => return Err(e),
            }
        }
        if let Some(e) = first_refusal(refusals) {
            return Err(e);
        }
        let mut operands = values.into_iter();
        let mut acc = operands
            .next()
            .ok_or_else(|| CoreError::Internal("a condition has no operand".to_string()))?;
        for next in operands {
            acc = if settles {
                pwa_bool_or(&acc, &next)?
            } else {
                pwa_bool_and(&acc, &next)?
            };
        }
        Ok(acc)
    }

    fn eval_expr(&self, expr: &Expr) -> Result<PwaVal, CoreError> {
        match expr {
            Expr::Const(r) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::Determined(CellFormula::Num(Affine::constant(*r)))),
            ),
            Expr::Sym(s) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::Determined(CellFormula::Sym(s.clone()))),
            ),
            Expr::Tags(set) => Pwa::constant_over(
                self.lo,
                self.hi,
                CellVal::new(Outcome::Determined(CellFormula::Set(set.clone()))),
            ),
            Expr::Param(name) => {
                let bound_affine = match self.binding {
                    SweepBinding::SingleAxis(axis) if name == axis => Some(Affine::identity()),
                    SweepBinding::Line(line) => line.get(name).copied(),
                    _ => None,
                };
                if let Some(aff) = bound_affine {
                    Pwa::constant_over(
                        self.lo,
                        self.hi,
                        CellVal::new(Outcome::Determined(CellFormula::Num(aff))),
                    )
                } else {
                    match self.fixed_params.get(name).copied().flatten() {
                        Some(v) => Pwa::constant_over(
                            self.lo,
                            self.hi,
                            CellVal::new(Outcome::Determined(CellFormula::Num(Affine::constant(
                                v,
                            )))),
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
            Expr::Add(a, b) => {
                let la = pwa_val_as_num(&self.eval_expr(a)?)?;
                let rb = pwa_val_as_num(&self.eval_expr(b)?)?;
                Ok(pwa_num_to_val(pwa_add(&la, &rb)?))
            }
            Expr::Sub(a, b) => {
                let la = pwa_val_as_num(&self.eval_expr(a)?)?;
                let rb = pwa_val_as_num(&self.eval_expr(b)?)?;
                Ok(pwa_num_to_val(pwa_sub(&la, &rb)?))
            }
            Expr::Scale { factor, expr } => {
                let inner = pwa_val_as_num(&self.eval_expr(expr)?)?;
                Ok(pwa_num_to_val(pwa_scale(*factor, &inner)?))
            }
            Expr::Mul(a, b) => {
                let la = pwa_val_as_num(&self.eval_expr(a)?)?;
                let rb = pwa_val_as_num(&self.eval_expr(b)?)?;
                Ok(pwa_num_to_val(pwa_mul(&la, &rb)?))
            }
            Expr::Min(args) => {
                let mut acc = pwa_val_as_num(&self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = pwa_val_as_num(&self.eval_expr(e)?)?;
                    acc = pwa_minmax(&acc, &rhs, true)?;
                }
                Ok(pwa_num_to_val(acc))
            }
            Expr::Max(args) => {
                let mut acc = pwa_val_as_num(&self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = pwa_val_as_num(&self.eval_expr(e)?)?;
                    acc = pwa_minmax(&acc, &rhs, false)?;
                }
                Ok(pwa_num_to_val(acc))
            }
            Expr::Clamp { expr, min, max } => {
                let val = pwa_val_as_num(&self.eval_expr(expr)?)?;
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
                Ok(pwa_num_to_val(pwa_minmax(&floored, &max_p, true)?))
            }
            Expr::TagIf { label, cond, tag } => {
                let c = self.eval_cond(cond)?;
                Ok(pwa_tag_if(&c, label.as_deref(), tag))
            }
            Expr::SetUnion(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    let rhs = self.eval_expr(e)?;
                    acc = pwa_set_union(&acc, &rhs)?;
                }
                Ok(acc)
            }
            Expr::SetDiff(a, b) => {
                let la = self.eval_expr(a)?;
                let rb = self.eval_expr(b)?;
                pwa_set_diff(&la, &rb)
            }
            Expr::When {
                label,
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.eval_cond(cond)?;
                let need_then = has_true(&c);
                let need_else = has_false(&c);
                let t = if need_then {
                    Some(self.eval_expr(then_expr)?)
                } else {
                    None
                };
                let e = if need_else {
                    Some(self.eval_expr(else_expr)?)
                } else {
                    None
                };
                let t_tag = label.as_ref().map(|l| format!("{}:then", l));
                let e_tag = label.as_ref().map(|l| format!("{}:else", l));
                pwa_when_val(&c, t_tag, e_tag, t.as_ref(), e.as_ref())
            }
            Expr::FirstMatch {
                label,
                cases,
                default_expr,
            } => self.eval_first_match(label.as_deref(), cases, default_expr),
            Expr::Brackets {
                label,
                input,
                tiers,
            } => {
                let inp = pwa_val_as_num(&self.eval_expr(input)?)?;
                let mapped: Vec<(Option<Rational>, Rational, Option<String>)> = tiers
                    .iter()
                    .map(|t| (t.up_to, t.rate, t.label.clone()))
                    .collect();
                Ok(pwa_num_to_val(pwa_brackets(
                    label.as_deref(),
                    &inp,
                    &mapped,
                )?))
            }
            Expr::LinearPhaseout {
                label,
                base,
                metric,
                start,
                end,
            } => {
                let b = pwa_val_as_num(&self.eval_expr(base)?)?;
                let m = pwa_val_as_num(&self.eval_expr(metric)?)?;
                Ok(pwa_num_to_val(pwa_linear_phaseout(
                    label.as_deref(),
                    &b,
                    &m,
                    *start,
                    *end,
                )?))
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

    /// Evaluates `first_match` iteratively (stack depth independent of case count)
    /// with strict cone-of-influence short-circuiting: a case's `then` is evaluated
    /// only where its condition can be true, and the remaining chain only where it
    /// can be false.
    fn eval_first_match(
        &self,
        label: Option<&str>,
        cases: &[graphula_ir::MatchCase],
        default_expr: &Expr,
    ) -> Result<PwaVal, CoreError> {
        let mut pieces = Vec::new();
        let mut reached_default = true;
        for case in cases {
            let c = self.eval_cond(&case.cond)?;
            let t = if has_true(&c) {
                Some(self.eval_expr(&case.then_expr)?)
            } else {
                None
            };
            let need_else = has_false(&c);
            let t_tag = Some(match label {
                Some(lbl) => format!("{}:{}", lbl, case.name),
                None => case.name.clone(),
            });
            pieces.push((c, t_tag, t));
            if !need_else {
                reached_default = false;
                break;
            }
        }
        let mut acc = if reached_default {
            let mut def = self.eval_expr(default_expr)?;
            if let Some(lbl) = label {
                let tag = format!("{}:default", lbl);
                for seg in &mut def.segments {
                    seg.value.branches.insert(tag.clone());
                }
                def = def.coalesce();
            }
            Some(def)
        } else {
            None
        };
        while let Some((c, t_tag, t)) = pieces.pop() {
            acc = Some(pwa_when_val(&c, t_tag, None, t.as_ref(), acc.as_ref())?);
        }
        acc.ok_or_else(|| CoreError::Internal("first_match produced no value".to_string()))
    }
}

pub fn select_outputs(
    graph: &FormulaGraph,
    requested: &[String],
) -> Result<Vec<String>, CoreError> {
    if requested.is_empty() {
        let last = graph.nodes.last().ok_or_else(|| {
            CoreError::InvalidInput(format!("graph '{}' defines no output nodes", graph.id))
        })?;
        return Ok(vec![last.id.clone()]);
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

/// Validates and resolves an affine 1D line `p(t) = origin + t * direction` against `graph`.
///
/// Returns `(resolved_origin, active_direction, line_affines)`:
/// - `resolved_origin` maps every pinned or active parameter to its exact `p_0` coordinate
///   (defaulting omitted active parameters from `graph.param_def(k).default`).
/// - `active_direction` holds the non-zero direction components (`d_j != 0`).
/// - `line_affines` maps every parameter in `resolved_origin` to `d_j * t + p_{0,j}`.
#[allow(clippy::type_complexity)]
pub fn resolve_param_line(
    graph: &FormulaGraph,
    origin: &BTreeMap<String, Rational>,
    direction: &BTreeMap<String, Rational>,
) -> Result<
    (
        BTreeMap<String, Rational>,
        BTreeMap<String, Rational>,
        BTreeMap<String, Affine>,
    ),
    CoreError,
> {
    for name in origin.keys() {
        if graph.param_def(name).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown line origin parameter '{}'",
                name
            )));
        }
    }
    let mut active_direction = BTreeMap::new();
    for (name, &d) in direction {
        if graph.param_def(name).is_none() {
            return Err(CoreError::InvalidInput(format!(
                "unknown direction parameter '{}'",
                name
            )));
        }
        if !d.is_zero() {
            active_direction.insert(name.clone(), d);
        }
    }
    if active_direction.is_empty() {
        return Err(CoreError::InvalidInput(
            "line direction must have at least one non-zero component".to_string(),
        ));
    }

    let mut resolved_origin = origin.clone();
    for name in active_direction.keys() {
        if !resolved_origin.contains_key(name) {
            let def = graph
                .param_def(name)
                .and_then(|p| p.default)
                .ok_or_else(|| {
                    CoreError::InvalidInput(format!(
                        "missing origin value for direction parameter '{}' (no default declared)",
                        name
                    ))
                })?;
            resolved_origin.insert(name.clone(), def);
        }
    }

    let mut line_affines = BTreeMap::new();
    for (name, &p0) in &resolved_origin {
        let slope = active_direction
            .get(name)
            .copied()
            .unwrap_or(Rational::ZERO);
        line_affines.insert(
            name.clone(),
            Affine {
                slope,
                intercept: p0,
            },
        );
    }

    Ok((resolved_origin, active_direction, line_affines))
}

/// Formats an active rational direction vector into a deterministic canonical label.
pub fn format_line_axis(direction: &BTreeMap<String, Rational>) -> String {
    direction
        .iter()
        .map(|(k, v)| format!("{}={}", k, v.to_exact_string()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Discretizes `graph` along an exact affine rational line `p(t) = origin + t * direction`
/// over scalar parameter `t in [t_lo, t_hi]`.
///
/// Fails closed with `CoreError::NonAffineSweep` if any node multiplies two expressions that
/// both vary non-trivially along `t` (for example two simultaneously swept parameters).
pub fn discretize_line(
    graph: &FormulaGraph,
    origin: &BTreeMap<String, Rational>,
    direction: &BTreeMap<String, Rational>,
    t_lo: Rational,
    t_hi: Rational,
    state: &StateInput,
    requested_outputs: &[String],
) -> Result<Atlas, CoreError> {
    if t_lo > t_hi {
        return Err(CoreError::InvalidRange(format!(
            "sweep min ({}) exceeds max ({})",
            t_lo, t_hi
        )));
    }
    let (_, active_direction, line_affines) = resolve_param_line(graph, origin, direction)?;
    let axis_label = format_line_axis(&active_direction);
    let excluded: Vec<&str> = line_affines.keys().map(String::as_str).collect();
    discretize_with_binding(
        graph,
        &axis_label,
        SweepBinding::Line(&line_affines),
        t_lo,
        t_hi,
        state,
        requested_outputs,
        &excluded,
    )
}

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
    discretize_with_binding(
        graph,
        axis,
        SweepBinding::SingleAxis(axis),
        lo,
        hi,
        state,
        requested_outputs,
        &[axis],
    )
}

#[allow(clippy::too_many_arguments)]
fn discretize_with_binding(
    graph: &FormulaGraph,
    axis: &str,
    binding: SweepBinding<'_>,
    lo: Rational,
    hi: Rational,
    state: &StateInput,
    requested_outputs: &[String],
    excluded_params: &[&str],
) -> Result<Atlas, CoreError> {
    let resolved = state.resolve_inputs(graph, excluded_params)?;
    let output_ids = select_outputs(graph, requested_outputs)?;

    let mut ctx = EvalCtx {
        binding,
        lo,
        hi,
        circumstances: &resolved.circumstances,
        set_circumstances: &resolved.set_circumstances,
        fixed_params: &resolved.params,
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
        let pwa = ctx.node_values.get(oid).ok_or_else(|| {
            CoreError::Internal(format!(
                "output node '{}' missing after evaluating graph '{}'",
                oid, graph.id
            ))
        })?;
        selected_pwas.insert(oid.clone(), pwa.clone());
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
            let at_lo = cell.outcome.clone().try_map(|f| f.eval_at(interval.lo))?;
            let at_hi = cell.outcome.clone().try_map(|f| f.eval_at(interval.hi))?;
            let marginal_slope = match &cell.outcome {
                Outcome::Determined(CellFormula::Num(aff)) => Some(aff.slope),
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
        let mut has_label_flip = false;
        let mut has_kink = false;
        let mut value_jumps = BTreeMap::new();
        let mut slope_jumps = BTreeMap::new();
        let mut label_flips = BTreeMap::new();
        let mut tag_flips = BTreeMap::new();

        for oid in &output_ids {
            let lo_out = &left.outputs[oid];
            let hi_out = &right.outputs[oid];
            if lo_out.formula.status_tag() != hi_out.formula.status_tag() {
                status_changed = true;
            }
            match (&lo_out.formula, &hi_out.formula) {
                (
                    Outcome::Determined(CellFormula::Num(lf)),
                    Outcome::Determined(CellFormula::Num(rf)),
                ) => {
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
                (
                    Outcome::Determined(CellFormula::Sym(ls)),
                    Outcome::Determined(CellFormula::Sym(rs)),
                ) => {
                    if ls != rs {
                        has_label_flip = true;
                        label_flips.insert(oid.clone(), (ls.clone(), rs.clone()));
                    }
                }
                (
                    Outcome::Determined(CellFormula::Set(lset)),
                    Outcome::Determined(CellFormula::Set(rset)),
                ) if lset != rset => {
                    has_label_flip = true;
                    let added: BTreeSet<String> = rset.difference(lset).cloned().collect();
                    let removed: BTreeSet<String> = lset.difference(rset).cloned().collect();
                    tag_flips.insert(oid.clone(), (added, removed));
                }
                _ => {}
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
        } else if has_label_flip {
            BoundaryKind::LabelFlip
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
            label_flips,
            tag_flips,
            activated_branches,
            deactivated_branches,
        });
    }

    let (circumstances, set_circumstances, missing_circumstances) = resolved.split_circumstances();
    Ok(Atlas {
        graph_id: graph.id.clone(),
        axis: axis.to_string(),
        lo,
        hi,
        circumstances,
        set_circumstances,
        missing_circumstances,
        fixed_params: resolved.params,
        defaulted: resolved.defaulted,
        regimes,
        boundaries,
    })
}

pub fn eval_point(
    graph: &FormulaGraph,
    state: &StateInput,
    axis_window: Option<(&str, Rational, Rational)>,
    requested_outputs: &[String],
) -> Result<PointEval, CoreError> {
    eval_point_fired_only(graph, state, axis_window, requested_outputs, false)
}

/// Evaluates a single point, optionally omitting branches of non-firing `tag_if` rules
/// (`fired_only = true`, M12 §3.7). Rejects `fired_only = true` when `axis_window` is set.
pub fn eval_point_fired_only(
    graph: &FormulaGraph,
    state: &StateInput,
    axis_window: Option<(&str, Rational, Rational)>,
    requested_outputs: &[String],
    fired_only: bool,
) -> Result<PointEval, CoreError> {
    if let Some((axis, lo, hi)) = axis_window {
        if fired_only {
            return Err(CoreError::InvalidInput(
                "--fired-only applies to point evaluation, not --axis sweeps".to_string(),
            ));
        }
        let resolved = state.resolve_inputs(graph, &[])?;
        let output_ids = select_outputs(graph, requested_outputs)?;
        let axis_val = resolved
            .params
            .get(axis)
            .copied()
            .flatten()
            .ok_or_else(|| {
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
            let val = rout.formula.clone().try_map(|f| f.eval_at(axis_val))?;
            outputs.insert(oid.clone(), val);
            if let Some(s) = rout.marginal_slope {
                marginal_slopes.insert(oid.clone(), s);
            }
        }
        let (circumstances, set_circumstances, missing_circumstances) =
            resolved.split_circumstances();
        return Ok(PointEval {
            graph_id: graph.id.clone(),
            circumstances,
            set_circumstances,
            missing_circumstances,
            params: resolved.params,
            defaulted: resolved.defaulted,
            outputs,
            active_branches: regime.active_branches.clone(),
            citations: regime.citations.clone(),
            regime_interval: Some(regime.interval),
            marginal_slopes,
        });
    }

    let plan = EvalPlan::compile(graph)?;
    let mut scratch = EvalScratch::new();
    plan.eval_point_by_names_mode(state, requested_outputs, &mut scratch, fired_only)
}

#[cfg(test)]
pub(crate) fn eval_point_legacy(
    graph: &FormulaGraph,
    state: &StateInput,
    requested_outputs: &[String],
) -> Result<PointEval, CoreError> {
    let resolved = state.resolve_inputs(graph, &[])?;
    let output_ids = select_outputs(graph, requested_outputs)?;
    let mut ctx = PointCtx {
        graph,
        circumstances: &resolved.circumstances,
        set_circumstances: &resolved.set_circumstances,
        params: &resolved.params,
        node_values: BTreeMap::new(),
    };

    let mut outputs = BTreeMap::new();
    let mut active_branches = BTreeSet::new();
    let mut citations = BTreeSet::new();
    for oid in &output_ids {
        let cell = ctx.eval_node(oid)?;
        active_branches.extend(cell.branches.iter().cloned());
        citations.extend(cell.citations.iter().cloned());
        outputs.insert(oid.clone(), cell.outcome);
    }

    let (circumstances, set_circumstances, missing_circumstances) = resolved.split_circumstances();
    Ok(PointEval {
        graph_id: graph.id.clone(),
        circumstances,
        set_circumstances,
        missing_circumstances,
        params: resolved.params,
        defaulted: resolved.defaulted,
        outputs,
        active_branches,
        citations,
        regime_interval: None,
        marginal_slopes: BTreeMap::new(),
    })
}

#[cfg(test)]
struct PointCtx<'a> {
    graph: &'a FormulaGraph,
    circumstances: &'a BTreeMap<String, Option<String>>,
    set_circumstances: &'a BTreeMap<String, Option<BTreeSet<String>>>,
    params: &'a BTreeMap<String, Option<Rational>>,
    node_values: BTreeMap<&'a str, CellVal<ScalarValue>>,
}

#[cfg(test)]
fn scalar_cmp(lhs: Rational, op: CmpOp, rhs: Rational) -> bool {
    match op {
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ge => lhs >= rhs,
        CmpOp::Gt => lhs > rhs,
    }
}

#[cfg(test)]
fn scalar_as_num(v: CellVal<ScalarValue>) -> Result<CellVal<Rational>, CoreError> {
    let outcome = match v.outcome {
        Outcome::Determined(ScalarValue::Num(r)) => Outcome::Determined(r),
        Outcome::Determined(other) => {
            return Err(CoreError::TypeMismatch(format!(
                "expected numeric value, got {}",
                other
            )))
        }
        Outcome::Unresolved(m) => Outcome::Unresolved(m),
        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
    };
    Ok(CellVal::with_provenance(outcome, v.branches, v.citations))
}

#[cfg(test)]
fn scalar_num_to_val(v: CellVal<Rational>) -> CellVal<ScalarValue> {
    CellVal::with_provenance(v.outcome.map(ScalarValue::Num), v.branches, v.citations)
}

#[cfg(test)]
impl<'a> PointCtx<'a> {
    fn eval_node(&mut self, node_id: &str) -> Result<CellVal<ScalarValue>, CoreError> {
        if let Some(cached) = self.node_values.get(node_id) {
            return Ok(cached.clone());
        }
        let node = self
            .graph
            .node_def(node_id)
            .ok_or_else(|| CoreError::Internal(format!("unknown node '{}'", node_id)))?;
        let mut cell = self.eval_expr(&node.expr)?;
        if !node.citations.is_empty() {
            cell.citations.extend(node.citations.iter().cloned());
        }
        self.node_values.insert(node.id.as_str(), cell.clone());
        Ok(cell)
    }

    /// An `and` (`settles` is `false`) or an `or` (`settles` is `true`) over all its operands at
    /// this point, as the regime engine combines them. An operand that settles the condition and
    /// cites nothing prunes the others, with any refusal met in them.
    fn settle(&mut self, args: &[Condition], settles: bool) -> Result<CellVal<bool>, CoreError> {
        // The operands are folded as they are evaluated and the one that is kept is moved, so
        // that no operand is copied and no list of them is kept.
        let mut acc: Option<CellVal<bool>> = None;
        let mut refusals: Vec<CoreError> = Vec::new();
        for c in args {
            match self.eval_cond(c) {
                Ok(v) if prunes(&v, settles) => return Ok(v),
                Ok(v) => {
                    acc = Some(match acc.take() {
                        None => v,
                        Some(held) => settle_owned(held, v, settles),
                    })
                }
                Err(e) if is_refusal(&e) => refusals.push(e),
                Err(e) => return Err(e),
            }
        }
        if let Some(e) = first_refusal(refusals) {
            return Err(e);
        }
        acc.ok_or_else(|| CoreError::Internal("a condition has no operand".to_string()))
    }

    fn eval_cond(&mut self, cond: &Condition) -> Result<CellVal<bool>, CoreError> {
        match cond {
            Condition::Cmp { op, lhs, rhs } => {
                let mut l = scalar_as_num(self.eval_expr(lhs)?)?;
                let r = scalar_as_num(self.eval_expr(rhs)?)?;
                l.branches.extend(r.branches);
                l.citations.extend(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |a, b| {
                    Ok::<bool, CoreError>(scalar_cmp(a, *op, b))
                })?;
                Ok(CellVal::with_provenance(outcome, l.branches, l.citations))
            }
            Condition::SymEq { expr, value } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(ScalarValue::Sym(s)) => Outcome::Determined(s == *value),
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(CellVal::with_provenance(outcome, v.branches, v.citations))
            }
            Condition::SymIn { expr, values } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(ScalarValue::Sym(s)) => {
                        Outcome::Determined(values.iter().any(|x| x == &s))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(CellVal::with_provenance(outcome, v.branches, v.citations))
            }
            Condition::HasTag { expr, tag } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(ScalarValue::Set(set)) => {
                        Outcome::Determined(set.contains(tag))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected set value for has_tag, got {}",
                            other
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(CellVal::with_provenance(outcome, v.branches, v.citations))
            }
            Condition::CircumstanceEq { name, value } => match self.circumstances.get(name) {
                Some(Some(actual)) => Ok(CellVal::new(Outcome::Determined(actual == value))),
                Some(None) => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
                None => Err(CoreError::InvalidInput(format!(
                    "missing circumstance '{}'",
                    name
                ))),
            },
            Condition::CircumstanceIn { name, values } => match self.circumstances.get(name) {
                Some(Some(actual)) => {
                    Ok(CellVal::new(Outcome::Determined(values.contains(actual))))
                }
                Some(None) => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
                None => Err(CoreError::InvalidInput(format!(
                    "missing circumstance '{}'",
                    name
                ))),
            },
            Condition::SetIntersects { name, values } => match self.set_circumstances.get(name) {
                Some(Some(actual)) => Ok(CellVal::new(Outcome::Determined(
                    values.iter().any(|v| actual.contains(v)),
                ))),
                Some(None) => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
                None => Err(CoreError::InvalidInput(format!(
                    "missing set circumstance '{}'",
                    name
                ))),
            },
            Condition::SetContains { name, values } => match self.set_circumstances.get(name) {
                Some(Some(actual)) => Ok(CellVal::new(Outcome::Determined(
                    values.iter().all(|v| actual.contains(v)),
                ))),
                Some(None) => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
                None => Err(CoreError::InvalidInput(format!(
                    "missing set circumstance '{}'",
                    name
                ))),
            },
            Condition::SetSubset { name, values } => match self.set_circumstances.get(name) {
                Some(Some(actual)) => Ok(CellVal::new(Outcome::Determined(
                    actual.iter().all(|v| values.contains(v)),
                ))),
                Some(None) => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
                None => Err(CoreError::InvalidInput(format!(
                    "missing set circumstance '{}'",
                    name
                ))),
            },
            Condition::ParamMissing(name) => {
                let missing = self.params.get(name).copied().flatten().is_none();
                Ok(CellVal::new(Outcome::Determined(missing)))
            }
            Condition::And(args) => self.settle(args, false),
            Condition::Or(args) => self.settle(args, true),
            Condition::Not(inner) => {
                let mut v = self.eval_cond(inner)?;
                v.outcome = v.outcome.map(|b| !b);
                Ok(v)
            }
        }
    }

    fn eval_first_match(
        &mut self,
        label: Option<&str>,
        cases: &[MatchCase],
        default_expr: &Expr,
    ) -> Result<CellVal<ScalarValue>, CoreError> {
        let mut branches = BTreeSet::new();
        let mut citations = BTreeSet::new();
        for case in cases {
            let cond = self.eval_cond(&case.cond)?;
            branches.extend(cond.branches);
            citations.extend(cond.citations);
            match cond.outcome {
                Outcome::Determined(true) => {
                    let mut chosen = self.eval_expr(&case.then_expr)?;
                    branches.extend(chosen.branches);
                    citations.extend(chosen.citations);
                    let tag = match label {
                        Some(lbl) => format!("{}:{}", lbl, case.name),
                        None => case.name.clone(),
                    };
                    branches.insert(tag);
                    chosen.branches = branches;
                    chosen.citations = citations;
                    return Ok(chosen);
                }
                Outcome::Determined(false) => {}
                Outcome::Unresolved(m) => {
                    return Ok(CellVal::with_provenance(
                        Outcome::Unresolved(m),
                        branches,
                        citations,
                    ));
                }
                Outcome::OutsideScope(b) => {
                    return Ok(CellVal::with_provenance(
                        Outcome::OutsideScope(b),
                        branches,
                        citations,
                    ));
                }
            }
        }
        let mut def = self.eval_expr(default_expr)?;
        branches.extend(def.branches);
        citations.extend(def.citations);
        if let Some(lbl) = label {
            branches.insert(format!("{}:default", lbl));
        }
        def.branches = branches;
        def.citations = citations;
        Ok(def)
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<CellVal<ScalarValue>, CoreError> {
        match expr {
            Expr::Const(r) => Ok(CellVal::new(Outcome::Determined(ScalarValue::Num(*r)))),
            Expr::Sym(s) => Ok(CellVal::new(Outcome::Determined(ScalarValue::Sym(
                s.clone(),
            )))),
            Expr::Tags(set) => Ok(CellVal::new(Outcome::Determined(ScalarValue::Set(
                set.clone(),
            )))),
            Expr::Param(name) => match self.params.get(name).copied().flatten() {
                Some(v) => Ok(CellVal::new(Outcome::Determined(ScalarValue::Num(v)))),
                None => Ok(CellVal::new(Outcome::Unresolved(name.clone()))),
            },
            Expr::Ref(node_id) => self.eval_node(node_id),
            Expr::Add(a, b) => {
                let mut l = scalar_as_num(self.eval_expr(a)?)?;
                let r = scalar_as_num(self.eval_expr(b)?)?;
                l.branches.extend(r.branches);
                l.citations.extend(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_add(y)?)
                })?;
                Ok(scalar_num_to_val(CellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            Expr::Sub(a, b) => {
                let mut l = scalar_as_num(self.eval_expr(a)?)?;
                let r = scalar_as_num(self.eval_expr(b)?)?;
                l.branches.extend(r.branches);
                l.citations.extend(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_sub(y)?)
                })?;
                Ok(scalar_num_to_val(CellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            Expr::Scale { factor, expr } => {
                let inner = scalar_as_num(self.eval_expr(expr)?)?;
                let outcome = inner
                    .outcome
                    .try_map(|r| Ok::<Rational, CoreError>(r.checked_mul(*factor)?))?;
                Ok(scalar_num_to_val(CellVal::with_provenance(
                    outcome,
                    inner.branches,
                    inner.citations,
                )))
            }
            Expr::Mul(a, b) => {
                let mut l = scalar_as_num(self.eval_expr(a)?)?;
                let r = scalar_as_num(self.eval_expr(b)?)?;
                l.branches.extend(r.branches);
                l.citations.extend(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_mul(y)?)
                })?;
                Ok(scalar_num_to_val(CellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            Expr::Min(args) => {
                let mut acc = scalar_as_num(self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = scalar_as_num(self.eval_expr(e)?)?;
                    acc.branches.extend(rhs.branches);
                    acc.citations.extend(rhs.citations);
                    acc.outcome = Outcome::combine(acc.outcome, rhs.outcome, |x, y| {
                        Ok::<Rational, CoreError>(x.min(y))
                    })?;
                }
                Ok(scalar_num_to_val(acc))
            }
            Expr::Max(args) => {
                let mut acc = scalar_as_num(self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = scalar_as_num(self.eval_expr(e)?)?;
                    acc.branches.extend(rhs.branches);
                    acc.citations.extend(rhs.citations);
                    acc.outcome = Outcome::combine(acc.outcome, rhs.outcome, |x, y| {
                        Ok::<Rational, CoreError>(x.max(y))
                    })?;
                }
                Ok(scalar_num_to_val(acc))
            }
            Expr::Clamp { expr, min, max } => {
                let inner = scalar_as_num(self.eval_expr(expr)?)?;
                let outcome = inner.outcome.map(|x| x.max(*min).min(*max));
                Ok(scalar_num_to_val(CellVal::with_provenance(
                    outcome,
                    inner.branches,
                    inner.citations,
                )))
            }
            Expr::TagIf { label, cond, tag } => {
                let mut c = self.eval_cond(cond)?;
                let outcome = match c.outcome {
                    Outcome::Determined(true) => {
                        if let Some(lbl) = label {
                            c.branches.insert(format!("{}:on", lbl));
                        }
                        let mut set = BTreeSet::new();
                        set.insert(tag.clone());
                        Outcome::Determined(ScalarValue::Set(set))
                    }
                    Outcome::Determined(false) => {
                        if let Some(lbl) = label {
                            c.branches.insert(format!("{}:off", lbl));
                        }
                        Outcome::Determined(ScalarValue::Set(BTreeSet::new()))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(CellVal::with_provenance(outcome, c.branches, c.citations))
            }
            Expr::SetUnion(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    let rhs = self.eval_expr(e)?;
                    acc.branches.extend(rhs.branches);
                    acc.citations.extend(rhs.citations);
                    acc.outcome =
                        Outcome::combine(acc.outcome, rhs.outcome, |x, y| match (x, y) {
                            (ScalarValue::Set(mut sa), ScalarValue::Set(sb)) => {
                                sa.extend(sb);
                                Ok(ScalarValue::Set(sa))
                            }
                            (lx, ly) => Err(CoreError::TypeMismatch(format!(
                                "set_union expects set operands, got {} and {}",
                                lx, ly
                            ))),
                        })?;
                }
                Ok(acc)
            }
            Expr::SetDiff(a, b) => {
                let mut l = self.eval_expr(a)?;
                let r = self.eval_expr(b)?;
                l.branches.extend(r.branches);
                l.citations.extend(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| match (x, y) {
                    (ScalarValue::Set(sa), ScalarValue::Set(sb)) => {
                        Ok(ScalarValue::Set(sa.difference(&sb).cloned().collect()))
                    }
                    (lx, ly) => Err(CoreError::TypeMismatch(format!(
                        "set_diff expects set operands, got {} and {}",
                        lx, ly
                    ))),
                })?;
                Ok(CellVal::with_provenance(outcome, l.branches, l.citations))
            }
            Expr::When {
                label,
                cond,
                then_expr,
                else_expr,
            } => {
                let mut c = self.eval_cond(cond)?;
                match c.outcome {
                    Outcome::Determined(true) => {
                        let mut t = self.eval_expr(then_expr)?;
                        c.branches.extend(t.branches);
                        c.citations.extend(t.citations);
                        if let Some(lbl) = label {
                            c.branches.insert(format!("{}:then", lbl));
                        }
                        t.branches = c.branches;
                        t.citations = c.citations;
                        Ok(t)
                    }
                    Outcome::Determined(false) => {
                        let mut e = self.eval_expr(else_expr)?;
                        c.branches.extend(e.branches);
                        c.citations.extend(e.citations);
                        if let Some(lbl) = label {
                            c.branches.insert(format!("{}:else", lbl));
                        }
                        e.branches = c.branches;
                        e.citations = c.citations;
                        Ok(e)
                    }
                    Outcome::Unresolved(m) => Ok(CellVal::with_provenance(
                        Outcome::Unresolved(m),
                        c.branches,
                        c.citations,
                    )),
                    Outcome::OutsideScope(b) => Ok(CellVal::with_provenance(
                        Outcome::OutsideScope(b),
                        c.branches,
                        c.citations,
                    )),
                }
            }
            Expr::FirstMatch {
                label,
                cases,
                default_expr,
            } => self.eval_first_match(label.as_deref(), cases, default_expr),
            Expr::Brackets {
                label,
                input,
                tiers,
            } => {
                let mut inp = scalar_as_num(self.eval_expr(input)?)?;
                let outcome = match inp.outcome {
                    Outcome::Determined(u_val) => {
                        if u_val <= Rational::ZERO {
                            if let Some(lbl) = label {
                                inp.branches.insert(format!("{}:zero", lbl));
                            }
                            Outcome::Determined(ScalarValue::Num(Rational::ZERO))
                        } else {
                            let mut prev_cap = Rational::ZERO;
                            let mut accum_tax = Rational::ZERO;
                            let mut matched_val: Option<Rational> = None;
                            for (idx, t) in tiers.iter().enumerate() {
                                let in_tier = match t.up_to {
                                    Some(cap) => u_val > prev_cap && u_val <= cap,
                                    None => u_val > prev_cap,
                                };
                                if in_tier {
                                    if let Some(lbl) = label {
                                        let name = t
                                            .label
                                            .as_deref()
                                            .map(|s| s.to_string())
                                            .unwrap_or_else(|| format!("tier_{}", idx + 1));
                                        inp.branches.insert(format!("{}:{}", lbl, name));
                                    }
                                    let excess = u_val.checked_sub(prev_cap)?;
                                    let tax = accum_tax.checked_add(excess.checked_mul(t.rate)?)?;
                                    matched_val = Some(tax);
                                    break;
                                }
                                if let Some(cap) = t.up_to {
                                    let width = cap.checked_sub(prev_cap)?;
                                    accum_tax =
                                        accum_tax.checked_add(width.checked_mul(t.rate)?)?;
                                    prev_cap = cap;
                                }
                            }
                            let res = match matched_val {
                                Some(v) => v,
                                None => {
                                    if let Some(lbl) = label {
                                        inp.branches.insert(format!("{}:capped", lbl));
                                    }
                                    accum_tax
                                }
                            };
                            Outcome::Determined(ScalarValue::Num(res))
                        }
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(CellVal::with_provenance(
                    outcome,
                    inp.branches,
                    inp.citations,
                ))
            }
            Expr::LinearPhaseout {
                label,
                base,
                metric,
                start,
                end,
            } => {
                let mut b = scalar_as_num(self.eval_expr(base)?)?;
                let m = scalar_as_num(self.eval_expr(metric)?)?;
                b.branches.extend(m.branches);
                b.citations.extend(m.citations);
                let width = end.checked_sub(*start)?;
                let outcome = match (b.outcome, m.outcome) {
                    (Outcome::Determined(fb), Outcome::Determined(fm)) => {
                        if fm <= *start {
                            if let Some(lbl) = label {
                                b.branches.insert(format!("{}:full", lbl));
                            }
                            Outcome::Determined(ScalarValue::Num(fb))
                        } else if fm >= *end {
                            if let Some(lbl) = label {
                                b.branches.insert(format!("{}:exhausted", lbl));
                            }
                            Outcome::Determined(ScalarValue::Num(Rational::ZERO))
                        } else {
                            if let Some(lbl) = label {
                                b.branches.insert(format!("{}:phaseout", lbl));
                            }
                            let rem = end.checked_sub(fm)?;
                            let frac = rem.checked_div(width)?;
                            Outcome::Determined(ScalarValue::Num(fb.checked_mul(frac)?))
                        }
                    }
                    (oa, ob) => Outcome::combine(oa, ob, |x, _| {
                        Ok::<ScalarValue, CoreError>(ScalarValue::Num(x))
                    })?,
                };
                Ok(CellVal::with_provenance(outcome, b.branches, b.citations))
            }
            Expr::Unresolved(m) => Ok(CellVal::new(Outcome::Unresolved(m.clone()))),
            Expr::OutsideScope(b) => Ok(CellVal::new(Outcome::OutsideScope(b.clone()))),
        }
    }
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
    let mut label_changes = BTreeMap::new();
    let mut tag_changes = BTreeMap::new();
    for (oid, va) in &a.outputs {
        let vb = &b.outputs[oid];
        match (va, vb) {
            (
                Outcome::Determined(ScalarValue::Num(xa)),
                Outcome::Determined(ScalarValue::Num(xb)),
            ) => {
                output_deltas.insert(oid.clone(), Some(xb.checked_sub(*xa)?));
            }
            (
                Outcome::Determined(ScalarValue::Sym(sa)),
                Outcome::Determined(ScalarValue::Sym(sb)),
            ) => {
                if sa != sb {
                    label_changes.insert(oid.clone(), (sa.clone(), sb.clone()));
                }
            }
            (
                Outcome::Determined(ScalarValue::Set(seta)),
                Outcome::Determined(ScalarValue::Set(setb)),
            ) => {
                if seta != setb {
                    let added: BTreeSet<String> = setb.difference(seta).cloned().collect();
                    let removed: BTreeSet<String> = seta.difference(setb).cloned().collect();
                    tag_changes.insert(oid.clone(), (added, removed));
                }
            }
            _ => {
                output_deltas.insert(oid.clone(), None);
            }
        }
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
        label_changes,
        tag_changes,
        slope_deltas,
        activated_branches,
        deactivated_branches,
        added_citations,
        removed_citations,
    })
}
