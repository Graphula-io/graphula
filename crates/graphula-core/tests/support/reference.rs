//! Reference interpreter for `graphula/v1`, written from `spec/graphula-v1.md`.
//!
//! It answers for one point at a time. It builds no regimes, prunes nothing and tracks no
//! provenance. With the code under test it shares only `Rational`, `Outcome` and the IR types.
//! It does not evaluate the branch of a `when` that is not taken, nor a case of a `first_match`
//! after the one that matches. It evaluates every operand of an `and` or an `or`, including one
//! that another operand prunes, and where that arithmetic leaves `i128` it has no answer.

use std::collections::{BTreeMap, BTreeSet};

use graphula_ir::{BracketTier, CmpOp, Condition, Expr, FormulaGraph, Outcome, Rational};

/// A value of one of the three `graphula/v1` types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefValue {
    Num(Rational),
    Sym(String),
    Set(BTreeSet<String>),
}

/// Why the reference could not answer. Neither is a property failure by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefError {
    /// Exact arithmetic left `i128`. The case is skipped and counted.
    Arithmetic,
    /// The graph or the point is not what a validated case should be. This is a harness bug.
    Malformed(String),
}

type Res<T> = Result<Outcome<T>, RefError>;

/// §2 precedence: `outside_scope` over `unresolved` over `determined`; among equals the left wins.
fn both<A, B, C>(
    a: Outcome<A>,
    b: Outcome<B>,
    f: impl FnOnce(A, B) -> Result<C, RefError>,
) -> Res<C> {
    match (a, b) {
        (Outcome::OutsideScope(s), _) => Ok(Outcome::OutsideScope(s)),
        (_, Outcome::OutsideScope(s)) => Ok(Outcome::OutsideScope(s)),
        (Outcome::Unresolved(m), _) => Ok(Outcome::Unresolved(m)),
        (_, Outcome::Unresolved(m)) => Ok(Outcome::Unresolved(m)),
        (Outcome::Determined(x), Outcome::Determined(y)) => Ok(Outcome::Determined(f(x, y)?)),
    }
}

fn arith<T>(r: Result<T, graphula_ir::RationalError>) -> Result<T, RefError> {
    r.map_err(|_| RefError::Arithmetic)
}

pub struct Reference<'a> {
    graph: &'a FormulaGraph,
    circumstances: &'a BTreeMap<String, String>,
    params: &'a BTreeMap<String, Option<Rational>>,
    /// Evaluate `<` as `<=`. Exists only so the gate can show that the harness detects a wrong answer.
    mutant: bool,
    /// Evaluate `and` and `or` from left to right and stop at the first operand that settles the
    /// result or is not determined, which was the rule before operand order stopped mattering.
    /// Exists only so a test can count the cases in which that rule depends on the order.
    left_to_right: bool,
    memo: BTreeMap<String, Outcome<RefValue>>,
    /// Identity of every `cmp` consulted so far whose two sides were equal numbers.
    ties: BTreeSet<usize>,
}

impl<'a> Reference<'a> {
    pub fn new(
        graph: &'a FormulaGraph,
        circumstances: &'a BTreeMap<String, String>,
        params: &'a BTreeMap<String, Option<Rational>>,
    ) -> Self {
        Reference {
            graph,
            circumstances,
            params,
            mutant: false,
            left_to_right: false,
            memo: BTreeMap::new(),
            ties: BTreeSet::new(),
        }
    }

    pub fn mutant(mut self) -> Self {
        self.mutant = true;
        self
    }

    pub fn left_to_right(mut self) -> Self {
        self.left_to_right = true;
        self
    }

    /// The comparisons consulted so far whose two sides were equal, each named by the address of
    /// its condition in the graph. Two interpreters over the same graph name them alike, so a tie
    /// at one point can be looked up at another.
    pub fn ties(&self) -> &BTreeSet<usize> {
        &self.ties
    }

    /// The value of node `id` at this point.
    pub fn node(&mut self, id: &str) -> Res<RefValue> {
        if let Some(v) = self.memo.get(id) {
            return Ok(v.clone());
        }
        let graph = self.graph;
        let def = graph
            .node_def(id)
            .ok_or_else(|| RefError::Malformed(format!("unknown node '{}'", id)))?;
        let v = self.expr(&def.expr)?;
        self.memo.insert(id.to_string(), v.clone());
        Ok(v)
    }

    fn num(&mut self, e: &Expr) -> Res<Rational> {
        match self.expr(e)? {
            Outcome::Determined(RefValue::Num(r)) => Ok(Outcome::Determined(r)),
            Outcome::Determined(other) => Err(RefError::Malformed(format!(
                "expected a number, got {:?}",
                other
            ))),
            Outcome::Unresolved(m) => Ok(Outcome::Unresolved(m)),
            Outcome::OutsideScope(b) => Ok(Outcome::OutsideScope(b)),
        }
    }

    fn set(&mut self, e: &Expr) -> Res<BTreeSet<String>> {
        match self.expr(e)? {
            Outcome::Determined(RefValue::Set(s)) => Ok(Outcome::Determined(s)),
            Outcome::Determined(other) => Err(RefError::Malformed(format!(
                "expected a tag set, got {:?}",
                other
            ))),
            Outcome::Unresolved(m) => Ok(Outcome::Unresolved(m)),
            Outcome::OutsideScope(b) => Ok(Outcome::OutsideScope(b)),
        }
    }

    fn sym(&mut self, e: &Expr) -> Res<String> {
        match self.expr(e)? {
            Outcome::Determined(RefValue::Sym(s)) => Ok(Outcome::Determined(s)),
            Outcome::Determined(other) => Err(RefError::Malformed(format!(
                "expected a symbol, got {:?}",
                other
            ))),
            Outcome::Unresolved(m) => Ok(Outcome::Unresolved(m)),
            Outcome::OutsideScope(b) => Ok(Outcome::OutsideScope(b)),
        }
    }

    /// Left fold of a binary operation over one or more numeric operands; every operand is evaluated.
    fn fold_num(
        &mut self,
        args: &[Expr],
        f: fn(Rational, Rational) -> Result<Rational, RefError>,
    ) -> Res<Rational> {
        let mut acc = self.num(&args[0])?;
        for e in &args[1..] {
            let rhs = self.num(e)?;
            acc = both(acc, rhs, f)?;
        }
        Ok(acc)
    }

    fn expr(&mut self, e: &Expr) -> Res<RefValue> {
        let num_out = |o: Outcome<Rational>| o.map(RefValue::Num);
        match e {
            Expr::Const(r) => Ok(Outcome::Determined(RefValue::Num(*r))),
            Expr::Sym(s) => Ok(Outcome::Determined(RefValue::Sym(s.clone()))),
            Expr::Tags(t) => Ok(Outcome::Determined(RefValue::Set(t.clone()))),
            Expr::Param(name) => match self.params.get(name) {
                Some(Some(v)) => Ok(Outcome::Determined(RefValue::Num(*v))),
                Some(None) => Ok(Outcome::Unresolved(name.clone())),
                None => Err(RefError::Malformed(format!(
                    "param '{}' not supplied",
                    name
                ))),
            },
            Expr::Ref(id) => self.node(id),
            Expr::Add(a, b) => {
                let (x, y) = (self.num(a)?, self.num(b)?);
                Ok(num_out(both(x, y, |p, q| arith(p.checked_add(q)))?))
            }
            Expr::Sub(a, b) => {
                let (x, y) = (self.num(a)?, self.num(b)?);
                Ok(num_out(both(x, y, |p, q| arith(p.checked_sub(q)))?))
            }
            Expr::Mul(a, b) => {
                let (x, y) = (self.num(a)?, self.num(b)?);
                Ok(num_out(both(x, y, |p, q| arith(p.checked_mul(q)))?))
            }
            Expr::Scale { factor, expr } => {
                let x = self.num(expr)?;
                Ok(num_out(x.try_map(|p| arith(p.checked_mul(*factor)))?))
            }
            Expr::Min(args) => Ok(num_out(self.fold_num(args, |p, q| Ok(p.min(q)))?)),
            Expr::Max(args) => Ok(num_out(self.fold_num(args, |p, q| Ok(p.max(q)))?)),
            Expr::Clamp { expr, min, max } => {
                // min(max(expr, min), max)
                let x = self.num(expr)?;
                Ok(num_out(x.map(|p| p.max(*min).min(*max))))
            }
            Expr::TagIf { cond, tag, .. } => Ok(self.cond(cond)?.map(|on| {
                let mut s = BTreeSet::new();
                if on {
                    s.insert(tag.clone());
                }
                RefValue::Set(s)
            })),
            Expr::SetUnion(args) => {
                let mut acc = self.set(&args[0])?;
                for a in &args[1..] {
                    let rhs = self.set(a)?;
                    acc = both(acc, rhs, |mut l, r| {
                        l.extend(r);
                        Ok(l)
                    })?;
                }
                Ok(acc.map(RefValue::Set))
            }
            Expr::SetDiff(a, b) => {
                let (l, r) = (self.set(a)?, self.set(b)?);
                Ok(both(l, r, |l, r| Ok(l.difference(&r).cloned().collect()))?.map(RefValue::Set))
            }
            Expr::When {
                cond,
                then_expr,
                else_expr,
                ..
            } => match self.cond(cond)? {
                Outcome::Determined(true) => self.expr(then_expr),
                Outcome::Determined(false) => self.expr(else_expr),
                Outcome::Unresolved(m) => Ok(Outcome::Unresolved(m)),
                Outcome::OutsideScope(b) => Ok(Outcome::OutsideScope(b)),
            },
            Expr::FirstMatch {
                cases,
                default_expr,
                ..
            } => {
                for case in cases {
                    match self.cond(&case.cond)? {
                        Outcome::Determined(true) => return self.expr(&case.then_expr),
                        Outcome::Determined(false) => {}
                        Outcome::Unresolved(m) => return Ok(Outcome::Unresolved(m)),
                        Outcome::OutsideScope(b) => return Ok(Outcome::OutsideScope(b)),
                    }
                }
                self.expr(default_expr)
            }
            Expr::Brackets { input, tiers, .. } => {
                let x = self.num(input)?;
                Ok(num_out(x.try_map(|u| brackets(u, tiers))?))
            }
            Expr::LinearPhaseout {
                base,
                metric,
                start,
                end,
                ..
            } => {
                let (b, m) = (self.num(base)?, self.num(metric)?);
                let (start, end) = (*start, *end);
                Ok(num_out(both(b, m, |b, m| {
                    if m <= start {
                        Ok(b)
                    } else if m >= end {
                        Ok(Rational::ZERO)
                    } else {
                        let remaining = arith(end.checked_sub(m))?;
                        let width = arith(end.checked_sub(start))?;
                        arith(b.checked_mul(arith(remaining.checked_div(width))?))
                    }
                })?))
            }
            Expr::Unresolved(m) => Ok(Outcome::Unresolved(m.clone())),
            Expr::OutsideScope(b) => Ok(Outcome::OutsideScope(b.clone())),
        }
    }

    fn cond(&mut self, c: &Condition) -> Res<bool> {
        match c {
            Condition::Cmp { op, lhs, rhs } => {
                let (l, r) = (self.num(lhs)?, self.num(rhs)?);
                let mutant = self.mutant;
                let op = *op;
                if let (Outcome::Determined(a), Outcome::Determined(b)) = (&l, &r) {
                    if a == b {
                        self.ties.insert(c as *const Condition as usize);
                    }
                }
                both(l, r, |l, r| {
                    Ok(match op {
                        CmpOp::Lt if mutant => l <= r,
                        CmpOp::Lt => l < r,
                        CmpOp::Le => l <= r,
                        CmpOp::Eq => l == r,
                        CmpOp::Ge => l >= r,
                        CmpOp::Gt => l > r,
                    })
                })
            }
            Condition::SymEq { expr, value } => Ok(self.sym(expr)?.map(|s| &s == value)),
            Condition::SymIn { expr, values } => Ok(self.sym(expr)?.map(|s| values.contains(&s))),
            Condition::HasTag { expr, tag } => Ok(self.set(expr)?.map(|s| s.contains(tag))),
            Condition::CircumstanceEq { name, value } => {
                Ok(Outcome::Determined(self.circumstance(name)? == value))
            }
            Condition::CircumstanceIn { name, values } => {
                let actual = self.circumstance(name)?;
                Ok(Outcome::Determined(values.contains(actual)))
            }
            Condition::SetIntersects { name, .. }
            | Condition::SetContains { name, .. }
            | Condition::SetSubset { name, .. } => Err(RefError::Malformed(format!(
                "set circumstance '{}' is not modeled by scalar reference evaluator",
                name
            ))),
            Condition::ParamMissing(name) => match self.params.get(name) {
                Some(v) => Ok(Outcome::Determined(v.is_none())),
                None => Err(RefError::Malformed(format!(
                    "param '{}' not supplied",
                    name
                ))),
            },
            // Every operand is evaluated, and their order does not matter.
            Condition::And(args) => self.settle(args, false),
            Condition::Or(args) => self.settle(args, true),
            Condition::Not(inner) => Ok(self.cond(inner)?.map(|b| !b)),
        }
    }

    /// An `and` (`settles` is `false`) or an `or` (`settles` is `true`) over all its operands.
    ///
    /// An operand equal to `settles` decides: one `false` makes an `and` false, one `true` makes
    /// an `or` true. With none, an operand that is out of scope makes the result out of scope,
    /// and otherwise an unresolved one makes it unresolved; of several of one kind, the message
    /// that sorts first is reported. With every operand determined and none deciding, the
    /// result is the other value.
    fn settle(&mut self, args: &[Condition], settles: bool) -> Res<bool> {
        if self.left_to_right {
            for a in args {
                let v = self.cond(a)?;
                if v != Outcome::Determined(!settles) {
                    return Ok(v);
                }
            }
            return Ok(Outcome::Determined(!settles));
        }
        let mut outcomes = Vec::with_capacity(args.len());
        for a in args {
            outcomes.push(self.cond(a)?);
        }
        if outcomes.contains(&Outcome::Determined(settles)) {
            return Ok(Outcome::Determined(settles));
        }
        let outside = outcomes.iter().filter_map(|o| match o {
            Outcome::OutsideScope(m) => Some(m),
            _ => None,
        });
        if let Some(m) = outside.min() {
            return Ok(Outcome::OutsideScope(m.clone()));
        }
        let unresolved = outcomes.iter().filter_map(|o| match o {
            Outcome::Unresolved(m) => Some(m),
            _ => None,
        });
        if let Some(m) = unresolved.min() {
            return Ok(Outcome::Unresolved(m.clone()));
        }
        Ok(Outcome::Determined(!settles))
    }

    fn circumstance(&self, name: &str) -> Result<&'a String, RefError> {
        self.circumstances
            .get(name)
            .ok_or_else(|| RefError::Malformed(format!("circumstance '{}' not supplied", name)))
    }
}

/// Progressive marginal schedule on `max(0, input)`: each tier taxes, at its rate, the part of the
/// input that lies between the previous tier's cap and its own. A tier with no cap is open-ended.
/// Above the last cap of a schedule with no open tier, nothing more is added.
fn brackets(input: Rational, tiers: &[BracketTier]) -> Result<Rational, RefError> {
    let u = input.max(Rational::ZERO);
    let mut total = Rational::ZERO;
    let mut floor = Rational::ZERO;
    for tier in tiers {
        let top = match tier.up_to {
            Some(cap) => u.min(cap),
            None => u,
        };
        if top > floor {
            let part = arith(top.checked_sub(floor))?;
            total = arith(total.checked_add(arith(part.checked_mul(tier.rate))?))?;
        }
        match tier.up_to {
            Some(cap) => floor = cap,
            None => break,
        }
    }
    Ok(total)
}
