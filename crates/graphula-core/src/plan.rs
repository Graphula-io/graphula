//! Precompiled evaluation plan (`EvalPlan`) for indexed point evaluation.
//!
//! Compiles a [`FormulaGraph`] once into dense integer-indexed tables with pre-interned,
//! lexically ordered branch/citation IDs and flat per-record scratch buffers. Preserves exact
//! rational arithmetic and M6.4 order-independence bit-for-bit with zero `O(N)` node scans.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use graphula_ir::{
    BracketTier, CircumstanceKind, CmpOp, Condition, Expr, FormulaGraph, Outcome, Rational,
};

use crate::engine::{PointEval, StateInput};
use crate::pwa::{first_refusal, is_refusal, settle_outcome, CoreError, ScalarValue};

/// Compact, lexically-ordered set of interned `u32` IDs.
///
/// - `Empty`: zero allocations.
/// - `Bits(u128)`: zero allocations for IDs in `0..128` (covers most real policy graphs).
/// - `Single(u32)`: zero allocations for a single ID `>= 128` (e.g. a leaf rule in a 10k-rule graph).
/// - `Many(BTreeSet<u32>)`: small-to-large merged sorted set when `>= 2` elements include an ID `>= 128`.
///
/// Invariants:
/// - `Bits(m)` always has `m != 0`.
/// - `Single(id)` always has `id >= 128`.
/// - `Many(s)` is always non-empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum IdSet {
    #[default]
    Empty,
    Bits(u128),
    Single(u32),
    Many(BTreeSet<u32>),
}

impl IdSet {
    #[inline]
    pub(crate) fn singleton(id: u32) -> Self {
        if id < 128 {
            IdSet::Bits(1u128 << id)
        } else {
            IdSet::Single(id)
        }
    }

    pub(crate) fn from_ids(ids: impl IntoIterator<Item = u32>) -> Self {
        let mut set = IdSet::Empty;
        for id in ids {
            set.insert(id);
        }
        set
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, IdSet::Empty)
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        match self {
            IdSet::Empty => 0,
            IdSet::Bits(m) => m.count_ones() as usize,
            IdSet::Single(_) => 1,
            IdSet::Many(s) => s.len(),
        }
    }

    #[inline]
    pub(crate) fn contains(&self, id: u32) -> bool {
        match self {
            IdSet::Empty => false,
            IdSet::Bits(m) => id < 128 && ((*m >> id) & 1) != 0,
            IdSet::Single(x) => *x == id,
            IdSet::Many(s) => s.contains(&id),
        }
    }

    #[inline]
    pub(crate) fn insert(&mut self, id: u32) {
        match self {
            IdSet::Empty => *self = IdSet::singleton(id),
            IdSet::Bits(m) => {
                if id < 128 {
                    *m |= 1u128 << id;
                } else {
                    let mut s = bits_to_btreeset(*m);
                    s.insert(id);
                    *self = IdSet::Many(s);
                }
            }
            IdSet::Single(x) => {
                if *x != id {
                    let mut s = BTreeSet::new();
                    s.insert(*x);
                    s.insert(id);
                    *self = IdSet::Many(s);
                }
            }
            IdSet::Many(s) => {
                s.insert(id);
            }
        }
    }

    #[inline]
    pub(crate) fn union_assign(&mut self, other: IdSet) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        match (self, other) {
            (IdSet::Bits(a), IdSet::Bits(b)) => {
                *a |= b;
            }
            (IdSet::Many(a), IdSet::Single(id)) => {
                a.insert(id);
            }
            (this @ IdSet::Single(_), IdSet::Many(mut b)) => {
                if let IdSet::Single(id) = *this {
                    b.insert(id);
                }
                *this = IdSet::Many(b);
            }
            (IdSet::Many(a), IdSet::Many(mut b)) => {
                if a.len() < b.len() {
                    std::mem::swap(a, &mut b);
                }
                a.extend(b);
            }
            (IdSet::Many(a), IdSet::Bits(mut m)) => {
                while m != 0 {
                    let tz = m.trailing_zeros();
                    a.insert(tz);
                    m &= m - 1;
                }
            }
            (this @ IdSet::Bits(_), IdSet::Many(mut b)) => {
                if let IdSet::Bits(mut m) = *this {
                    while m != 0 {
                        let tz = m.trailing_zeros();
                        b.insert(tz);
                        m &= m - 1;
                    }
                }
                *this = IdSet::Many(b);
            }
            (this @ IdSet::Bits(_), IdSet::Single(id)) => {
                if let IdSet::Bits(m) = *this {
                    let mut s = bits_to_btreeset(m);
                    s.insert(id);
                    *this = IdSet::Many(s);
                }
            }
            (this @ IdSet::Single(_), IdSet::Bits(m)) => {
                if let IdSet::Single(id) = *this {
                    let mut s = bits_to_btreeset(m);
                    s.insert(id);
                    *this = IdSet::Many(s);
                }
            }
            (this @ IdSet::Single(_), IdSet::Single(y)) => {
                if let IdSet::Single(x) = *this {
                    if x != y {
                        let mut s = BTreeSet::new();
                        s.insert(x);
                        s.insert(y);
                        *this = IdSet::Many(s);
                    }
                }
            }
            (IdSet::Empty, _) | (_, IdSet::Empty) => unreachable!(),
        }
    }

    #[inline]
    pub(crate) fn union_borrow(&mut self, other: &IdSet) {
        match other {
            IdSet::Empty => {}
            IdSet::Bits(b) => self.union_assign(IdSet::Bits(*b)),
            IdSet::Single(id) => self.insert(*id),
            IdSet::Many(b) => match self {
                IdSet::Empty => *self = IdSet::Many(b.clone()),
                IdSet::Bits(m) => {
                    let mut s = b.clone();
                    let mut rem = *m;
                    while rem != 0 {
                        let tz = rem.trailing_zeros();
                        s.insert(tz);
                        rem &= rem - 1;
                    }
                    *self = IdSet::Many(s);
                }
                IdSet::Single(id) => {
                    let mut s = b.clone();
                    s.insert(*id);
                    *self = IdSet::Many(s);
                }
                IdSet::Many(a) => {
                    a.extend(b.iter().copied());
                }
            },
        }
    }

    pub(crate) fn difference(&self, other: &IdSet) -> IdSet {
        match (self, other) {
            (IdSet::Empty, _) => IdSet::Empty,
            (a, IdSet::Empty) => a.clone(),
            (IdSet::Bits(a), IdSet::Bits(b)) => {
                let res = *a & !*b;
                if res == 0 {
                    IdSet::Empty
                } else {
                    IdSet::Bits(res)
                }
            }
            _ => {
                let mut out = IdSet::Empty;
                for id in self.iter() {
                    if !other.contains(id) {
                        out.insert(id);
                    }
                }
                out
            }
        }
    }

    #[inline]
    pub(crate) fn intersects(&self, other: &IdSet) -> bool {
        match (self, other) {
            (IdSet::Empty, _) | (_, IdSet::Empty) => false,
            (IdSet::Bits(a), IdSet::Bits(b)) => (*a & *b) != 0,
            (IdSet::Single(id), s) | (s, IdSet::Single(id)) => s.contains(*id),
            _ => {
                if self.len() <= other.len() {
                    self.iter().any(|id| other.contains(id))
                } else {
                    other.iter().any(|id| self.contains(id))
                }
            }
        }
    }

    #[inline]
    pub(crate) fn is_superset_of(&self, other: &IdSet) -> bool {
        match (self, other) {
            (_, IdSet::Empty) => true,
            (IdSet::Empty, _) => false,
            (IdSet::Bits(a), IdSet::Bits(b)) => (*a & *b) == *b,
            _ => other.len() <= self.len() && other.iter().all(|id| self.contains(id)),
        }
    }

    /// Exact lexical comparison of two sorted ID sets, matching `BTreeSet<u32>::cmp`.
    /// Because IDs in `EvalPlan` are assigned in sorted lexical order of their strings,
    /// `cmp_lex` matches `BTreeSet<String>::cmp` identically.
    #[inline]
    pub(crate) fn cmp_lex(&self, other: &Self) -> Ordering {
        match (self, other) {
            (IdSet::Empty, IdSet::Empty) => Ordering::Equal,
            (IdSet::Empty, _) => Ordering::Less,
            (_, IdSet::Empty) => Ordering::Greater,
            (IdSet::Bits(a), IdSet::Bits(b)) => {
                let diff = *a ^ *b;
                if diff == 0 {
                    return Ordering::Equal;
                }
                let k = diff.trailing_zeros();
                let a_rest = *a >> k;
                let b_rest = *b >> k;
                if a_rest == 0 {
                    Ordering::Less
                } else if b_rest == 0 {
                    Ordering::Greater
                } else if (a_rest & 1) != 0 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            }
            (IdSet::Single(a), IdSet::Single(b)) => a.cmp(b),
            _ => self.iter().cmp(other.iter()),
        }
    }

    pub(crate) fn iter(&self) -> IdSetIter<'_> {
        match self {
            IdSet::Empty => IdSetIter::Empty,
            IdSet::Bits(m) => IdSetIter::Bits(*m),
            IdSet::Single(id) => IdSetIter::Single(Some(*id)),
            IdSet::Many(s) => IdSetIter::Many(s.iter()),
        }
    }
}

fn bits_to_btreeset(mut m: u128) -> BTreeSet<u32> {
    let mut s = BTreeSet::new();
    while m != 0 {
        let tz = m.trailing_zeros();
        s.insert(tz);
        m &= m - 1;
    }
    s
}

pub(crate) enum IdSetIter<'a> {
    Empty,
    Bits(u128),
    Single(Option<u32>),
    Many(std::collections::btree_set::Iter<'a, u32>),
}

impl Iterator for IdSetIter<'_> {
    type Item = u32;

    #[inline]
    fn next(&mut self) -> Option<u32> {
        match self {
            IdSetIter::Empty => None,
            IdSetIter::Bits(m) => {
                if *m == 0 {
                    None
                } else {
                    let tz = m.trailing_zeros();
                    *m &= *m - 1;
                    Some(tz)
                }
            }
            IdSetIter::Single(opt) => opt.take(),
            IdSetIter::Many(it) => it.next().copied(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PlanScalar {
    Num(Rational),
    Sym(u32),
    Set(IdSet),
}

#[derive(Debug, Clone)]
struct PlanCellVal<T> {
    outcome: Outcome<T>,
    branches: IdSet,
    citations: IdSet,
}

impl<T> PlanCellVal<T> {
    #[inline]
    fn new(outcome: Outcome<T>) -> Self {
        Self {
            outcome,
            branches: IdSet::Empty,
            citations: IdSet::Empty,
        }
    }

    #[inline]
    fn with_provenance(outcome: Outcome<T>, branches: IdSet, citations: IdSet) -> Self {
        Self {
            outcome,
            branches,
            citations,
        }
    }
}

#[inline]
fn plan_prunes(v: &PlanCellVal<bool>, settles: bool) -> bool {
    v.outcome == Outcome::Determined(settles) && v.branches.is_empty() && v.citations.is_empty()
}

#[inline]
fn plan_reads_less(a: &PlanCellVal<bool>, b: &PlanCellVal<bool>) -> bool {
    let ka = a.branches.len() + a.citations.len();
    let kb = b.branches.len() + b.citations.len();
    match ka.cmp(&kb) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => match a.branches.cmp_lex(&b.branches) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => a.citations.cmp_lex(&b.citations) == Ordering::Less,
        },
    }
}

#[inline]
fn plan_settle_owned(
    mut a: PlanCellVal<bool>,
    b: PlanCellVal<bool>,
    settles: bool,
) -> PlanCellVal<bool> {
    let settled = Outcome::Determined(settles);
    match (a.outcome == settled, b.outcome == settled) {
        (true, true) => {
            if plan_reads_less(&b, &a) {
                b
            } else {
                a
            }
        }
        (true, false) => a,
        (false, true) => b,
        (false, false) => {
            let outcome = settle_outcome(&a.outcome, &b.outcome, settles);
            a.branches.union_assign(b.branches);
            a.citations.union_assign(b.citations);
            PlanCellVal::with_provenance(outcome, a.branches, a.citations)
        }
    }
}

#[derive(Debug, Clone)]
struct PlanParam {
    name: String,
    default: Option<Rational>,
}

#[derive(Debug, Clone)]
struct PlanCirc {
    name: String,
    kind: CircumstanceKind,
    values: Vec<String>,
    value_index: HashMap<String, u32>,
    default_scalar: Option<u32>,
    default_set: Option<IdSet>,
}

#[derive(Debug, Clone)]
struct PlanMatchCase {
    branch: u32,
    cond: PlanCond,
    then_expr: PlanExpr,
}

#[derive(Debug, Clone)]
struct PlanBracketTier {
    up_to: Option<Rational>,
    rate: Rational,
    branch: Option<u32>,
}

#[derive(Debug, Clone)]
enum PlanCond {
    Cmp {
        op: CmpOp,
        lhs: Box<PlanExpr>,
        rhs: Box<PlanExpr>,
    },
    SymEq {
        expr: Box<PlanExpr>,
        sym_id: u32,
    },
    SymIn {
        expr: Box<PlanExpr>,
        sym_ids: Vec<u32>,
    },
    HasTag {
        expr: Box<PlanExpr>,
        tag_id: u32,
    },
    CircumstanceEq {
        circ_idx: usize,
        val_idx: Option<u32>,
    },
    CircumstanceIn {
        circ_idx: usize,
        val_set: IdSet,
    },
    MissingCirc(String),
    SetIntersects {
        circ_idx: usize,
        mask: IdSet,
    },
    SetContains {
        circ_idx: usize,
        mask: IdSet,
        impossible: bool,
    },
    SetSubset {
        circ_idx: usize,
        mask: IdSet,
    },
    MissingSetCirc(String),
    ParamMissing {
        param_idx: Option<usize>,
    },
    And(Vec<PlanCond>),
    Or(Vec<PlanCond>),
    Not(Box<PlanCond>),
}

#[derive(Debug, Clone)]
enum PlanExpr {
    Const(Rational),
    Param {
        param_idx: Option<usize>,
        name: String,
    },
    Sym(u32),
    Tags(IdSet),
    Ref(usize),
    MissingRef(String),
    Add(Box<PlanExpr>, Box<PlanExpr>),
    Sub(Box<PlanExpr>, Box<PlanExpr>),
    Scale {
        factor: Rational,
        expr: Box<PlanExpr>,
    },
    Mul(Box<PlanExpr>, Box<PlanExpr>),
    Min(Vec<PlanExpr>),
    Max(Vec<PlanExpr>),
    Clamp {
        expr: Box<PlanExpr>,
        min: Rational,
        max: Rational,
    },
    TagIf {
        on_branch: Option<u32>,
        off_branch: Option<u32>,
        cond: PlanCond,
        tag_id: u32,
    },
    SetUnion(Vec<PlanExpr>),
    SetDiff(Box<PlanExpr>, Box<PlanExpr>),
    When {
        then_branch: Option<u32>,
        else_branch: Option<u32>,
        cond: PlanCond,
        then_expr: Box<PlanExpr>,
        else_expr: Box<PlanExpr>,
    },
    FirstMatch {
        default_branch: Option<u32>,
        cases: Vec<PlanMatchCase>,
        default_expr: Box<PlanExpr>,
    },
    Brackets {
        zero_branch: Option<u32>,
        capped_branch: Option<u32>,
        input: Box<PlanExpr>,
        tiers: Vec<PlanBracketTier>,
    },
    LinearPhaseout {
        full_branch: Option<u32>,
        exhausted_branch: Option<u32>,
        phaseout_branch: Option<u32>,
        base: Box<PlanExpr>,
        metric: Box<PlanExpr>,
        start: Rational,
        end: Rational,
    },
    Unresolved(String),
    OutsideScope(String),
}

#[derive(Debug, Clone)]
struct PlanNode {
    id: String,
    citations: IdSet,
    expr: PlanExpr,
    ref_count: u32,
    /// Unconditional leading `Ref` dependencies (evaluated before any fallible op in this node)
    /// so deep DAG chains unwind iteratively without risking Rust stack overflow.
    uncond_refs: Vec<usize>,
}

/// Reusable per-thread working memory for evaluating many records against one [`EvalPlan`].
#[derive(Debug, Default)]
pub struct EvalScratch {
    params: Vec<Option<Rational>>,
    scalar_circs: Vec<Option<u32>>,
    set_circs: Vec<Option<IdSet>>,
    defaulted_params: Vec<usize>,
    defaulted_circs: Vec<usize>,
    node_cache: Vec<Option<PlanCellVal<PlanScalar>>>,
    touched_nodes: Vec<usize>,
    work_stack: Vec<(usize, bool)>,
    visited_marks: Vec<u32>,
    visit_epoch: u32,
}

impl EvalScratch {
    pub fn new() -> Self {
        Self::default()
    }

    fn prepare(&mut self, plan: &EvalPlan) {
        self.params.clear();
        self.params.resize(plan.params.len(), None);
        self.scalar_circs.clear();
        self.scalar_circs.resize(plan.circumstances.len(), None);
        self.set_circs.clear();
        self.set_circs.resize(plan.circumstances.len(), None);
        self.defaulted_params.clear();
        self.defaulted_circs.clear();

        if self.node_cache.len() < plan.nodes.len() {
            self.node_cache.resize(plan.nodes.len(), None);
        } else {
            for &idx in &self.touched_nodes {
                self.node_cache[idx] = None;
            }
        }
        self.touched_nodes.clear();
        self.work_stack.clear();

        if self.visited_marks.len() < plan.nodes.len() {
            self.visited_marks.resize(plan.nodes.len(), 0);
        }
    }

    #[inline]
    fn next_epoch(&mut self) -> u32 {
        self.visit_epoch = self.visit_epoch.wrapping_add(1);
        if self.visit_epoch == 0 {
            self.visited_marks.fill(0);
            self.visit_epoch = 1;
        }
        self.visit_epoch
    }
}

/// Slim point-evaluation result used by `batch_eval` and streaming `batch` to avoid cloning
/// input maps and citations that batch output does not emit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlimPointEval {
    pub outputs: BTreeMap<String, Outcome<ScalarValue>>,
    pub defaulted: BTreeSet<String>,
    pub active_branches: BTreeSet<String>,
}

/// Precompiled, immutable (`Send + Sync`) point-evaluation plan for a [`FormulaGraph`].
#[derive(Debug, Clone)]
pub struct EvalPlan {
    graph_id: String,
    params: Vec<PlanParam>,
    param_index: HashMap<String, usize>,
    circumstances: Vec<PlanCirc>,
    circ_index: HashMap<String, usize>,
    nodes: Vec<PlanNode>,
    node_index: HashMap<String, usize>,
    /// Strictly lexically sorted branch strings (so ID order == String lexical order).
    branches: Vec<String>,
    /// Strictly lexically sorted citation strings (so ID order == String lexical order).
    citations: Vec<String>,
    syms: Vec<String>,
    tags: Vec<String>,
}

struct InternTables {
    branch_map: HashMap<String, u32>,
    citation_map: HashMap<String, u32>,
    sym_map: HashMap<String, u32>,
    tag_map: HashMap<String, u32>,
}

fn collect_expr_strings(
    expr: &Expr,
    branches: &mut Vec<String>,
    syms: &mut Vec<String>,
    tags: &mut Vec<String>,
) {
    match expr {
        Expr::Const(_)
        | Expr::Param(_)
        | Expr::Ref(_)
        | Expr::Unresolved(_)
        | Expr::OutsideScope(_) => {}
        Expr::Sym(s) => syms.push(s.clone()),
        Expr::Tags(set) => {
            for t in set {
                tags.push(t.clone());
            }
        }
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::SetDiff(a, b) => {
            collect_expr_strings(a, branches, syms, tags);
            collect_expr_strings(b, branches, syms, tags);
        }
        Expr::Scale { expr, .. } | Expr::Clamp { expr, .. } => {
            collect_expr_strings(expr, branches, syms, tags);
        }
        Expr::Min(args) | Expr::Max(args) | Expr::SetUnion(args) => {
            for e in args {
                collect_expr_strings(e, branches, syms, tags);
            }
        }
        Expr::TagIf { label, cond, tag } => {
            if let Some(lbl) = label {
                branches.push(format!("{}:on", lbl));
                branches.push(format!("{}:off", lbl));
            }
            tags.push(tag.clone());
            collect_cond_strings(cond, branches, syms, tags);
        }
        Expr::When {
            label,
            cond,
            then_expr,
            else_expr,
        } => {
            if let Some(lbl) = label {
                branches.push(format!("{}:then", lbl));
                branches.push(format!("{}:else", lbl));
            }
            collect_cond_strings(cond, branches, syms, tags);
            collect_expr_strings(then_expr, branches, syms, tags);
            collect_expr_strings(else_expr, branches, syms, tags);
        }
        Expr::FirstMatch {
            label,
            cases,
            default_expr,
        } => {
            if let Some(lbl) = label {
                branches.push(format!("{}:default", lbl));
            }
            for c in cases {
                let tag = match label {
                    Some(lbl) => format!("{}:{}", lbl, c.name),
                    None => c.name.clone(),
                };
                branches.push(tag);
                collect_cond_strings(&c.cond, branches, syms, tags);
                collect_expr_strings(&c.then_expr, branches, syms, tags);
            }
            collect_expr_strings(default_expr, branches, syms, tags);
        }
        Expr::Brackets {
            label,
            input,
            tiers,
        } => {
            if let Some(lbl) = label {
                branches.push(format!("{}:zero", lbl));
                branches.push(format!("{}:capped", lbl));
                for (idx, t) in tiers.iter().enumerate() {
                    let name = t
                        .label
                        .as_deref()
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("tier_{}", idx + 1));
                    branches.push(format!("{}:{}", lbl, name));
                }
            }
            collect_expr_strings(input, branches, syms, tags);
        }
        Expr::LinearPhaseout {
            label,
            base,
            metric,
            ..
        } => {
            if let Some(lbl) = label {
                branches.push(format!("{}:full", lbl));
                branches.push(format!("{}:exhausted", lbl));
                branches.push(format!("{}:phaseout", lbl));
            }
            collect_expr_strings(base, branches, syms, tags);
            collect_expr_strings(metric, branches, syms, tags);
        }
    }
}

fn collect_cond_strings(
    cond: &Condition,
    branches: &mut Vec<String>,
    syms: &mut Vec<String>,
    tags: &mut Vec<String>,
) {
    match cond {
        Condition::Cmp { lhs, rhs, .. } => {
            collect_expr_strings(lhs, branches, syms, tags);
            collect_expr_strings(rhs, branches, syms, tags);
        }
        Condition::SymEq { expr, value } => {
            syms.push(value.clone());
            collect_expr_strings(expr, branches, syms, tags);
        }
        Condition::SymIn { expr, values } => {
            for v in values {
                syms.push(v.clone());
            }
            collect_expr_strings(expr, branches, syms, tags);
        }
        Condition::HasTag { expr, tag } => {
            tags.push(tag.clone());
            collect_expr_strings(expr, branches, syms, tags);
        }
        Condition::CircumstanceEq { .. }
        | Condition::CircumstanceIn { .. }
        | Condition::SetIntersects { .. }
        | Condition::SetContains { .. }
        | Condition::SetSubset { .. }
        | Condition::ParamMissing(_) => {}
        Condition::And(args) | Condition::Or(args) => {
            for c in args {
                collect_cond_strings(c, branches, syms, tags);
            }
        }
        Condition::Not(inner) => collect_cond_strings(inner, branches, syms, tags),
    }
}

fn finalize_sorted_table(mut raw: Vec<String>) -> (Vec<String>, HashMap<String, u32>) {
    raw.sort();
    raw.dedup();
    let mut map = HashMap::with_capacity(raw.len());
    for (idx, s) in raw.iter().enumerate() {
        map.insert(s.clone(), idx as u32);
    }
    (raw, map)
}

fn compile_cond(
    cond: &Condition,
    param_index: &HashMap<String, usize>,
    circ_index: &HashMap<String, usize>,
    circs: &[PlanCirc],
    node_index: &HashMap<String, usize>,
    intern: &InternTables,
    ref_counts: &mut [u32],
) -> PlanCond {
    match cond {
        Condition::Cmp { op, lhs, rhs } => PlanCond::Cmp {
            op: *op,
            lhs: Box::new(compile_expr(
                lhs,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            rhs: Box::new(compile_expr(
                rhs,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        },
        Condition::SymEq { expr, value } => PlanCond::SymEq {
            expr: Box::new(compile_expr(
                expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            sym_id: intern.sym_map[value],
        },
        Condition::SymIn { expr, values } => PlanCond::SymIn {
            expr: Box::new(compile_expr(
                expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            sym_ids: values.iter().map(|v| intern.sym_map[v]).collect(),
        },
        Condition::HasTag { expr, tag } => PlanCond::HasTag {
            expr: Box::new(compile_expr(
                expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            tag_id: intern.tag_map[tag],
        },
        Condition::CircumstanceEq { name, value } => match circ_index.get(name).copied() {
            Some(circ_idx) if circs[circ_idx].kind == CircumstanceKind::Scalar => {
                PlanCond::CircumstanceEq {
                    circ_idx,
                    val_idx: circs[circ_idx].value_index.get(value).copied(),
                }
            }
            _ => PlanCond::MissingCirc(name.clone()),
        },
        Condition::CircumstanceIn { name, values } => match circ_index.get(name).copied() {
            Some(circ_idx) if circs[circ_idx].kind == CircumstanceKind::Scalar => {
                let val_set = IdSet::from_ids(
                    values
                        .iter()
                        .filter_map(|v| circs[circ_idx].value_index.get(v).copied()),
                );
                PlanCond::CircumstanceIn { circ_idx, val_set }
            }
            _ => PlanCond::MissingCirc(name.clone()),
        },
        Condition::SetIntersects { name, values } => match circ_index.get(name).copied() {
            Some(circ_idx) if circs[circ_idx].kind == CircumstanceKind::Set => {
                let mask = IdSet::from_ids(
                    values
                        .iter()
                        .filter_map(|v| circs[circ_idx].value_index.get(v).copied()),
                );
                PlanCond::SetIntersects { circ_idx, mask }
            }
            _ => PlanCond::MissingSetCirc(name.clone()),
        },
        Condition::SetContains { name, values } => match circ_index.get(name).copied() {
            Some(circ_idx) if circs[circ_idx].kind == CircumstanceKind::Set => {
                let impossible = values
                    .iter()
                    .any(|v| !circs[circ_idx].value_index.contains_key(v));
                let mask = IdSet::from_ids(
                    values
                        .iter()
                        .filter_map(|v| circs[circ_idx].value_index.get(v).copied()),
                );
                PlanCond::SetContains {
                    circ_idx,
                    mask,
                    impossible,
                }
            }
            _ => PlanCond::MissingSetCirc(name.clone()),
        },
        Condition::SetSubset { name, values } => match circ_index.get(name).copied() {
            Some(circ_idx) if circs[circ_idx].kind == CircumstanceKind::Set => {
                let mask = IdSet::from_ids(
                    values
                        .iter()
                        .filter_map(|v| circs[circ_idx].value_index.get(v).copied()),
                );
                PlanCond::SetSubset { circ_idx, mask }
            }
            _ => PlanCond::MissingSetCirc(name.clone()),
        },
        Condition::ParamMissing(name) => PlanCond::ParamMissing {
            param_idx: param_index.get(name).copied(),
        },
        Condition::And(args) => PlanCond::And(
            args.iter()
                .map(|c| {
                    compile_cond(
                        c,
                        param_index,
                        circ_index,
                        circs,
                        node_index,
                        intern,
                        ref_counts,
                    )
                })
                .collect(),
        ),
        Condition::Or(args) => PlanCond::Or(
            args.iter()
                .map(|c| {
                    compile_cond(
                        c,
                        param_index,
                        circ_index,
                        circs,
                        node_index,
                        intern,
                        ref_counts,
                    )
                })
                .collect(),
        ),
        Condition::Not(inner) => PlanCond::Not(Box::new(compile_cond(
            inner,
            param_index,
            circ_index,
            circs,
            node_index,
            intern,
            ref_counts,
        ))),
    }
}

fn compile_expr(
    expr: &Expr,
    param_index: &HashMap<String, usize>,
    circ_index: &HashMap<String, usize>,
    circs: &[PlanCirc],
    node_index: &HashMap<String, usize>,
    intern: &InternTables,
    ref_counts: &mut [u32],
) -> PlanExpr {
    match expr {
        Expr::Const(r) => PlanExpr::Const(*r),
        Expr::Param(name) => PlanExpr::Param {
            param_idx: param_index.get(name).copied(),
            name: name.clone(),
        },
        Expr::Sym(s) => PlanExpr::Sym(intern.sym_map[s]),
        Expr::Tags(set) => PlanExpr::Tags(IdSet::from_ids(set.iter().map(|t| intern.tag_map[t]))),
        Expr::Ref(node_id) => match node_index.get(node_id).copied() {
            Some(idx) => {
                ref_counts[idx] = ref_counts[idx].saturating_add(1);
                PlanExpr::Ref(idx)
            }
            None => PlanExpr::MissingRef(node_id.clone()),
        },
        Expr::Add(a, b) => PlanExpr::Add(
            Box::new(compile_expr(
                a,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            Box::new(compile_expr(
                b,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        ),
        Expr::Sub(a, b) => PlanExpr::Sub(
            Box::new(compile_expr(
                a,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            Box::new(compile_expr(
                b,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        ),
        Expr::Scale { factor, expr } => PlanExpr::Scale {
            factor: *factor,
            expr: Box::new(compile_expr(
                expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        },
        Expr::Mul(a, b) => PlanExpr::Mul(
            Box::new(compile_expr(
                a,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            Box::new(compile_expr(
                b,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        ),
        Expr::Min(args) => PlanExpr::Min(
            args.iter()
                .map(|e| {
                    compile_expr(
                        e,
                        param_index,
                        circ_index,
                        circs,
                        node_index,
                        intern,
                        ref_counts,
                    )
                })
                .collect(),
        ),
        Expr::Max(args) => PlanExpr::Max(
            args.iter()
                .map(|e| {
                    compile_expr(
                        e,
                        param_index,
                        circ_index,
                        circs,
                        node_index,
                        intern,
                        ref_counts,
                    )
                })
                .collect(),
        ),
        Expr::Clamp { expr, min, max } => PlanExpr::Clamp {
            expr: Box::new(compile_expr(
                expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            min: *min,
            max: *max,
        },
        Expr::TagIf { label, cond, tag } => PlanExpr::TagIf {
            on_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:on", l)]),
            off_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:off", l)]),
            cond: compile_cond(
                cond,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            ),
            tag_id: intern.tag_map[tag],
        },
        Expr::SetUnion(args) => PlanExpr::SetUnion(
            args.iter()
                .map(|e| {
                    compile_expr(
                        e,
                        param_index,
                        circ_index,
                        circs,
                        node_index,
                        intern,
                        ref_counts,
                    )
                })
                .collect(),
        ),
        Expr::SetDiff(a, b) => PlanExpr::SetDiff(
            Box::new(compile_expr(
                a,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            Box::new(compile_expr(
                b,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        ),
        Expr::When {
            label,
            cond,
            then_expr,
            else_expr,
        } => PlanExpr::When {
            then_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:then", l)]),
            else_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:else", l)]),
            cond: compile_cond(
                cond,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            ),
            then_expr: Box::new(compile_expr(
                then_expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            else_expr: Box::new(compile_expr(
                else_expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        },
        Expr::FirstMatch {
            label,
            cases,
            default_expr,
        } => PlanExpr::FirstMatch {
            default_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:default", l)]),
            cases: cases
                .iter()
                .map(|c| {
                    let bkey = match label {
                        Some(lbl) => format!("{}:{}", lbl, c.name),
                        None => c.name.clone(),
                    };
                    PlanMatchCase {
                        branch: intern.branch_map[&bkey],
                        cond: compile_cond(
                            &c.cond,
                            param_index,
                            circ_index,
                            circs,
                            node_index,
                            intern,
                            ref_counts,
                        ),
                        then_expr: compile_expr(
                            &c.then_expr,
                            param_index,
                            circ_index,
                            circs,
                            node_index,
                            intern,
                            ref_counts,
                        ),
                    }
                })
                .collect(),
            default_expr: Box::new(compile_expr(
                default_expr,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
        },
        Expr::Brackets {
            label,
            input,
            tiers,
        } => PlanExpr::Brackets {
            zero_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:zero", l)]),
            capped_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:capped", l)]),
            input: Box::new(compile_expr(
                input,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            tiers: tiers
                .iter()
                .enumerate()
                .map(|(idx, t): (usize, &BracketTier)| {
                    let branch = label.as_ref().map(|lbl| {
                        let name = t
                            .label
                            .as_deref()
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("tier_{}", idx + 1));
                        intern.branch_map[&format!("{}:{}", lbl, name)]
                    });
                    PlanBracketTier {
                        up_to: t.up_to,
                        rate: t.rate,
                        branch,
                    }
                })
                .collect(),
        },
        Expr::LinearPhaseout {
            label,
            base,
            metric,
            start,
            end,
        } => PlanExpr::LinearPhaseout {
            full_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:full", l)]),
            exhausted_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:exhausted", l)]),
            phaseout_branch: label
                .as_ref()
                .map(|l| intern.branch_map[&format!("{}:phaseout", l)]),
            base: Box::new(compile_expr(
                base,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            metric: Box::new(compile_expr(
                metric,
                param_index,
                circ_index,
                circs,
                node_index,
                intern,
                ref_counts,
            )),
            start: *start,
            end: *end,
        },
        Expr::Unresolved(m) => PlanExpr::Unresolved(m.clone()),
        Expr::OutsideScope(b) => PlanExpr::OutsideScope(b.clone()),
    }
}

/// Conservative check: returns `false` only when evaluating `cond` cannot return `Err(...)`.
fn cond_can_error(cond: &PlanCond, node_can_error: &[bool]) -> bool {
    match cond {
        PlanCond::Cmp { lhs, rhs, .. } => {
            expr_can_error(lhs, node_can_error) || expr_can_error(rhs, node_can_error)
        }
        PlanCond::SymEq { expr, .. }
        | PlanCond::SymIn { expr, .. }
        | PlanCond::HasTag { expr, .. } => expr_can_error(expr, node_can_error),
        PlanCond::CircumstanceEq { .. }
        | PlanCond::CircumstanceIn { .. }
        | PlanCond::SetIntersects { .. }
        | PlanCond::SetContains { .. }
        | PlanCond::SetSubset { .. }
        | PlanCond::ParamMissing { .. } => false,
        PlanCond::MissingCirc(_) | PlanCond::MissingSetCirc(_) => true,
        PlanCond::And(args) | PlanCond::Or(args) => {
            args.iter().any(|c| cond_can_error(c, node_can_error))
        }
        PlanCond::Not(inner) => cond_can_error(inner, node_can_error),
    }
}

/// Conservative check: returns `false` only when evaluating `expr` cannot return `Err(...)`
/// (assuming a type-validated graph).
fn expr_can_error(expr: &PlanExpr, node_can_error: &[bool]) -> bool {
    match expr {
        PlanExpr::Const(_)
        | PlanExpr::Param { .. }
        | PlanExpr::Sym(_)
        | PlanExpr::Tags(_)
        | PlanExpr::Unresolved(_)
        | PlanExpr::OutsideScope(_) => false,
        PlanExpr::Ref(idx) => node_can_error[*idx],
        PlanExpr::MissingRef(_)
        | PlanExpr::Add(_, _)
        | PlanExpr::Sub(_, _)
        | PlanExpr::Scale { .. }
        | PlanExpr::Mul(_, _)
        | PlanExpr::Brackets { .. }
        | PlanExpr::LinearPhaseout { .. } => true,
        PlanExpr::Min(args) | PlanExpr::Max(args) | PlanExpr::SetUnion(args) => {
            args.iter().any(|e| expr_can_error(e, node_can_error))
        }
        PlanExpr::Clamp { expr, .. } => expr_can_error(expr, node_can_error),
        PlanExpr::SetDiff(a, b) => {
            expr_can_error(a, node_can_error) || expr_can_error(b, node_can_error)
        }
        PlanExpr::TagIf { cond, .. } => cond_can_error(cond, node_can_error),
        PlanExpr::When {
            cond,
            then_expr,
            else_expr,
            ..
        } => {
            cond_can_error(cond, node_can_error)
                || expr_can_error(then_expr, node_can_error)
                || expr_can_error(else_expr, node_can_error)
        }
        PlanExpr::FirstMatch {
            cases,
            default_expr,
            ..
        } => {
            cases.iter().any(|c| {
                cond_can_error(&c.cond, node_can_error)
                    || expr_can_error(&c.then_expr, node_can_error)
            }) || expr_can_error(default_expr, node_can_error)
        }
    }
}

/// Collects unconditional leading `Ref`s evaluated in exact left-to-right order before any
/// fallible operation or short-circuiting condition. Returns `true` if traversal may continue
/// to a subsequent sibling (i.e., this subexpression cannot error).
fn collect_uncond_expr_refs(
    expr: &PlanExpr,
    node_can_error: &[bool],
    out: &mut Vec<usize>,
) -> bool {
    match expr {
        PlanExpr::Const(_)
        | PlanExpr::Param { .. }
        | PlanExpr::Sym(_)
        | PlanExpr::Tags(_)
        | PlanExpr::Unresolved(_)
        | PlanExpr::OutsideScope(_) => true,
        PlanExpr::MissingRef(_) => false,
        PlanExpr::Ref(idx) => {
            out.push(*idx);
            !node_can_error[*idx]
        }
        PlanExpr::Add(a, b)
        | PlanExpr::Sub(a, b)
        | PlanExpr::Mul(a, b)
        | PlanExpr::LinearPhaseout {
            base: a, metric: b, ..
        } => {
            if collect_uncond_expr_refs(a, node_can_error, out) {
                let _ = collect_uncond_expr_refs(b, node_can_error, out);
            }
            false
        }
        PlanExpr::Scale { expr, .. } | PlanExpr::Brackets { input: expr, .. } => {
            let _ = collect_uncond_expr_refs(expr, node_can_error, out);
            false
        }
        PlanExpr::Clamp { expr, .. } => collect_uncond_expr_refs(expr, node_can_error, out),
        PlanExpr::SetDiff(a, b) => {
            collect_uncond_expr_refs(a, node_can_error, out)
                && collect_uncond_expr_refs(b, node_can_error, out)
        }
        PlanExpr::Min(args) | PlanExpr::Max(args) | PlanExpr::SetUnion(args) => {
            for e in args {
                if !collect_uncond_expr_refs(e, node_can_error, out) {
                    return false;
                }
            }
            true
        }
        PlanExpr::TagIf { cond, .. } => collect_uncond_cond_refs(cond, node_can_error, out),
        PlanExpr::When { cond, .. } => {
            let _ = collect_uncond_cond_refs(cond, node_can_error, out);
            // `then`/`else` are conditional, so never pre-evaluate past `cond`.
            false
        }
        PlanExpr::FirstMatch { cases, .. } => {
            if let Some(first) = cases.first() {
                let _ = collect_uncond_cond_refs(&first.cond, node_can_error, out);
            }
            false
        }
    }
}

fn collect_uncond_cond_refs(
    cond: &PlanCond,
    node_can_error: &[bool],
    out: &mut Vec<usize>,
) -> bool {
    match cond {
        PlanCond::Cmp { lhs, rhs, .. } => {
            collect_uncond_expr_refs(lhs, node_can_error, out)
                && collect_uncond_expr_refs(rhs, node_can_error, out)
        }
        PlanCond::SymEq { expr, .. }
        | PlanCond::SymIn { expr, .. }
        | PlanCond::HasTag { expr, .. } => collect_uncond_expr_refs(expr, node_can_error, out),
        PlanCond::Not(inner) => collect_uncond_cond_refs(inner, node_can_error, out),
        PlanCond::CircumstanceEq { .. }
        | PlanCond::CircumstanceIn { .. }
        | PlanCond::SetIntersects { .. }
        | PlanCond::SetContains { .. }
        | PlanCond::SetSubset { .. }
        | PlanCond::ParamMissing { .. } => true,
        // Never pre-evaluate inside And/Or because a pruning sibling can drop an operand's refusal.
        PlanCond::MissingCirc(_)
        | PlanCond::MissingSetCirc(_)
        | PlanCond::And(_)
        | PlanCond::Or(_) => false,
    }
}

impl EvalPlan {
    /// Compiles `graph` once into an indexed, immutable evaluation plan.
    pub fn compile(graph: &FormulaGraph) -> Result<Self, CoreError> {
        let mut param_index = HashMap::with_capacity(graph.params.len());
        let mut params = Vec::with_capacity(graph.params.len());
        for (i, p) in graph.params.iter().enumerate() {
            param_index.insert(p.name.clone(), i);
            params.push(PlanParam {
                name: p.name.clone(),
                default: p.default,
            });
        }

        let mut circ_index = HashMap::with_capacity(graph.circumstances.len());
        let mut circumstances = Vec::with_capacity(graph.circumstances.len());
        for (i, c) in graph.circumstances.iter().enumerate() {
            circ_index.insert(c.name.clone(), i);
            let mut value_index = HashMap::with_capacity(c.values.len());
            for (vi, v) in c.values.iter().enumerate() {
                value_index.insert(v.clone(), vi as u32);
            }
            let default_scalar = c.default.as_ref().and_then(|d| value_index.get(d).copied());
            let default_set = c
                .default_set
                .as_ref()
                .map(|ds| IdSet::from_ids(ds.iter().filter_map(|v| value_index.get(v).copied())));
            circumstances.push(PlanCirc {
                name: c.name.clone(),
                kind: c.kind,
                values: c.values.clone(),
                value_index,
                default_scalar,
                default_set,
            });
        }

        let mut node_index = HashMap::with_capacity(graph.nodes.len());
        let mut raw_branches = Vec::new();
        let mut raw_citations = Vec::new();
        let mut raw_syms = Vec::new();
        let mut raw_tags = Vec::new();

        for (i, n) in graph.nodes.iter().enumerate() {
            node_index.insert(n.id.clone(), i);
            for cit in &n.citations {
                raw_citations.push(cit.clone());
            }
            collect_expr_strings(&n.expr, &mut raw_branches, &mut raw_syms, &mut raw_tags);
        }

        let (branches, branch_map) = finalize_sorted_table(raw_branches);
        let (citations, citation_map) = finalize_sorted_table(raw_citations);
        let (syms, sym_map) = finalize_sorted_table(raw_syms);
        let (tags, tag_map) = finalize_sorted_table(raw_tags);
        let intern = InternTables {
            branch_map,
            citation_map,
            sym_map,
            tag_map,
        };

        let mut ref_counts = vec![0u32; graph.nodes.len()];
        let mut compiled_exprs = Vec::with_capacity(graph.nodes.len());
        for n in &graph.nodes {
            compiled_exprs.push(compile_expr(
                &n.expr,
                &param_index,
                &circ_index,
                &circumstances,
                &node_index,
                &intern,
                &mut ref_counts,
            ));
        }

        let mut node_can_error = vec![true; graph.nodes.len()];
        let mut nodes = Vec::with_capacity(graph.nodes.len());
        for (idx, (n, expr)) in graph.nodes.iter().zip(compiled_exprs).enumerate() {
            let can_err = expr_can_error(&expr, &node_can_error);
            node_can_error[idx] = can_err;
            let mut uncond_refs = Vec::new();
            let _ = collect_uncond_expr_refs(&expr, &node_can_error, &mut uncond_refs);
            let cit_ids = IdSet::from_ids(n.citations.iter().map(|c| intern.citation_map[c]));
            nodes.push(PlanNode {
                id: n.id.clone(),
                citations: cit_ids,
                expr,
                ref_count: ref_counts[idx],
                uncond_refs,
            });
        }

        Ok(EvalPlan {
            graph_id: graph.id.clone(),
            params,
            param_index,
            circumstances,
            circ_index,
            nodes,
            node_index,
            branches,
            citations,
            syms,
            tags,
        })
    }

    pub fn graph_id(&self) -> &str {
        &self.graph_id
    }

    pub fn node_index(&self, id: &str) -> Option<usize> {
        self.node_index.get(id).copied()
    }

    /// Resolves requested output node IDs (or the final node when empty) into dense node indices.
    pub fn select_output_indices(&self, requested: &[String]) -> Result<Vec<usize>, CoreError> {
        if requested.is_empty() {
            if self.nodes.is_empty() {
                return Err(CoreError::InvalidInput(format!(
                    "graph '{}' defines no output nodes",
                    self.graph_id
                )));
            }
            return Ok(vec![self.nodes.len() - 1]);
        }
        let mut out = Vec::with_capacity(requested.len());
        for id in requested {
            let idx = self.node_index.get(id).copied().ok_or_else(|| {
                CoreError::InvalidInput(format!(
                    "requested output node '{}' does not exist in graph '{}'",
                    id, self.graph_id
                ))
            })?;
            out.push(idx);
        }
        Ok(out)
    }

    fn resolve_into_scratch(
        &self,
        state: &StateInput,
        scratch: &mut EvalScratch,
    ) -> Result<(), CoreError> {
        scratch.prepare(self);

        for key in state.circumstances.keys() {
            let Some(&ci) = self.circ_index.get(key) else {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            };
            if self.circumstances[ci].kind != CircumstanceKind::Scalar {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' is set-valued; pass a list of values, not a scalar string",
                    key
                )));
            }
        }
        for key in state.set_circumstances.keys() {
            let Some(&ci) = self.circ_index.get(key) else {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            };
            if self.circumstances[ci].kind != CircumstanceKind::Set {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' is scalar-valued; pass a single string, not a list",
                    key
                )));
            }
            if state.circumstances.contains_key(key) {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' cannot be supplied as both scalar and set",
                    key
                )));
            }
        }
        for key in &state.missing_circumstances {
            if !self.circ_index.contains_key(key) {
                return Err(CoreError::InvalidInput(format!(
                    "unknown circumstance '{}'",
                    key
                )));
            }
            if state.circumstances.contains_key(key) || state.set_circumstances.contains_key(key) {
                return Err(CoreError::InvalidInput(format!(
                    "circumstance '{}' cannot be both set and marked missing",
                    key
                )));
            }
        }

        for (ci, c) in self.circumstances.iter().enumerate() {
            match c.kind {
                CircumstanceKind::Scalar => {
                    if state.missing_circumstances.contains(&c.name) {
                        scratch.scalar_circs[ci] = None;
                    } else if let Some(val) = state.circumstances.get(&c.name) {
                        let Some(&vid) = c.value_index.get(val) else {
                            return Err(CoreError::InvalidInput(format!(
                                "circumstance '{}' value '{}' is not in declared domain {:?}",
                                c.name, val, c.values
                            )));
                        };
                        scratch.scalar_circs[ci] = Some(vid);
                    } else if state.strict_missing {
                        scratch.scalar_circs[ci] = None;
                    } else if let Some(def) = c.default_scalar {
                        scratch.scalar_circs[ci] = Some(def);
                        scratch.defaulted_circs.push(ci);
                    } else {
                        return Err(CoreError::InvalidInput(format!(
                            "missing required circumstance '{}' (no default declared)",
                            c.name
                        )));
                    }
                }
                CircumstanceKind::Set => {
                    if state.missing_circumstances.contains(&c.name) {
                        scratch.set_circs[ci] = None;
                    } else if let Some(vals) = state.set_circumstances.get(&c.name) {
                        let mut set_ids = IdSet::Empty;
                        for val in vals {
                            let Some(&vid) = c.value_index.get(val) else {
                                return Err(CoreError::InvalidInput(format!(
                                    "set circumstance '{}' member '{}' is not in declared universe {:?}",
                                    c.name, val, c.values
                                )));
                            };
                            set_ids.insert(vid);
                        }
                        scratch.set_circs[ci] = Some(set_ids);
                    } else if state.strict_missing {
                        scratch.set_circs[ci] = None;
                    } else if let Some(def) = &c.default_set {
                        scratch.set_circs[ci] = Some(def.clone());
                        scratch.defaulted_circs.push(ci);
                    } else {
                        return Err(CoreError::InvalidInput(format!(
                            "missing required set circumstance '{}' (no default declared)",
                            c.name
                        )));
                    }
                }
            }
        }

        for key in state.params.keys() {
            if !self.param_index.contains_key(key) {
                return Err(CoreError::InvalidInput(format!("unknown param '{}'", key)));
            }
        }

        for (pi, p) in self.params.iter().enumerate() {
            if let Some(&val) = state.params.get(&p.name) {
                scratch.params[pi] = val;
            } else if state.strict_missing {
                scratch.params[pi] = None;
            } else if let Some(def) = p.default {
                scratch.params[pi] = Some(def);
                scratch.defaulted_params.push(pi);
            } else {
                scratch.params[pi] = None;
            }
        }
        Ok(())
    }

    fn materialize_scalar(&self, s: PlanScalar) -> ScalarValue {
        match s {
            PlanScalar::Num(r) => ScalarValue::Num(r),
            PlanScalar::Sym(id) => ScalarValue::Sym(self.syms[id as usize].clone()),
            PlanScalar::Set(ids) => {
                let mut set = BTreeSet::new();
                for id in ids.iter() {
                    set.insert(self.tags[id as usize].clone());
                }
                ScalarValue::Set(set)
            }
        }
    }

    fn materialize_outcome(&self, o: Outcome<PlanScalar>) -> Outcome<ScalarValue> {
        o.map(|s| self.materialize_scalar(s))
    }

    fn materialize_branches(&self, ids: &IdSet) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for id in ids.iter() {
            out.insert(self.branches[id as usize].clone());
        }
        out
    }

    fn materialize_citations(&self, ids: &IdSet) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for id in ids.iter() {
            out.insert(self.citations[id as usize].clone());
        }
        out
    }

    /// Evaluates a single point resolving output names after state validation (matching
    /// `engine::eval_point` error precedence).
    pub fn eval_point_by_names(
        &self,
        state: &StateInput,
        requested_outputs: &[String],
        scratch: &mut EvalScratch,
    ) -> Result<PointEval, CoreError> {
        self.eval_point_by_names_mode(state, requested_outputs, scratch, false)
    }

    /// Like [`EvalPlan::eval_point_by_names`], optionally omitting branches of non-firing
    /// `tag_if` rules (`fired_only = true`, M12 §3.7).
    pub fn eval_point_by_names_mode(
        &self,
        state: &StateInput,
        requested_outputs: &[String],
        scratch: &mut EvalScratch,
        fired_only: bool,
    ) -> Result<PointEval, CoreError> {
        self.resolve_into_scratch(state, scratch)?;
        let output_indices = self.select_output_indices(requested_outputs)?;
        self.eval_resolved_point(&output_indices, scratch, fired_only)
    }

    /// Evaluates a single point and returns the full [`PointEval`], matching `engine::eval_point`
    /// bit-for-bit.
    pub fn eval_point(
        &self,
        state: &StateInput,
        output_indices: &[usize],
        scratch: &mut EvalScratch,
    ) -> Result<PointEval, CoreError> {
        self.resolve_into_scratch(state, scratch)?;
        self.eval_resolved_point(output_indices, scratch, false)
    }

    fn eval_resolved_point(
        &self,
        output_indices: &[usize],
        scratch: &mut EvalScratch,
        fired_only: bool,
    ) -> Result<PointEval, CoreError> {
        let mut outputs = BTreeMap::new();
        let mut branch_ids = IdSet::Empty;
        let mut citation_ids = IdSet::Empty;
        {
            let mut ctx = PlanCtx {
                plan: self,
                scratch,
                output_indices,
                fired_only,
            };
            for &oidx in output_indices {
                let cell = ctx.eval_node(oidx)?;
                branch_ids.union_assign(cell.branches);
                citation_ids.union_assign(cell.citations);
                outputs.insert(
                    self.nodes[oidx].id.clone(),
                    self.materialize_outcome(cell.outcome),
                );
            }
        }

        let mut circumstances = BTreeMap::new();
        let mut set_circumstances = BTreeMap::new();
        let mut missing_circumstances = BTreeSet::new();
        for (ci, c) in self.circumstances.iter().enumerate() {
            match c.kind {
                CircumstanceKind::Scalar => match scratch.scalar_circs[ci] {
                    Some(vid) => {
                        circumstances.insert(c.name.clone(), c.values[vid as usize].clone());
                    }
                    None => {
                        missing_circumstances.insert(c.name.clone());
                    }
                },
                CircumstanceKind::Set => match &scratch.set_circs[ci] {
                    Some(ids) => {
                        let mut set = BTreeSet::new();
                        for vid in ids.iter() {
                            set.insert(c.values[vid as usize].clone());
                        }
                        set_circumstances.insert(c.name.clone(), set);
                    }
                    None => {
                        missing_circumstances.insert(c.name.clone());
                    }
                },
            }
        }

        let mut params = BTreeMap::new();
        for (pi, p) in self.params.iter().enumerate() {
            params.insert(p.name.clone(), scratch.params[pi]);
        }

        let mut defaulted = BTreeSet::new();
        for &ci in &scratch.defaulted_circs {
            defaulted.insert(self.circumstances[ci].name.clone());
        }
        for &pi in &scratch.defaulted_params {
            defaulted.insert(self.params[pi].name.clone());
        }

        Ok(PointEval {
            graph_id: self.graph_id.clone(),
            circumstances,
            set_circumstances,
            missing_circumstances,
            params,
            defaulted,
            outputs,
            active_branches: self.materialize_branches(&branch_ids),
            citations: self.materialize_citations(&citation_ids),
            regime_interval: None,
            marginal_slopes: BTreeMap::new(),
        })
    }

    /// Evaluates a single point for batch pipelines without materializing input parameter maps or
    /// citations that batch reports do not emit.
    pub fn eval_point_slim(
        &self,
        state: &StateInput,
        output_indices: &[usize],
        scratch: &mut EvalScratch,
        collect_branches: bool,
    ) -> Result<SlimPointEval, CoreError> {
        self.eval_point_slim_mode(state, output_indices, scratch, collect_branches, false)
    }

    /// Like [`EvalPlan::eval_point_slim`], optionally omitting branches of non-firing `tag_if`
    /// rules (`fired_only = true`, M12 §3.7).
    pub fn eval_point_slim_mode(
        &self,
        state: &StateInput,
        output_indices: &[usize],
        scratch: &mut EvalScratch,
        collect_branches: bool,
        fired_only: bool,
    ) -> Result<SlimPointEval, CoreError> {
        self.resolve_into_scratch(state, scratch)?;

        let mut outputs = BTreeMap::new();
        let mut branch_ids = IdSet::Empty;
        {
            let mut ctx = PlanCtx {
                plan: self,
                scratch,
                output_indices,
                fired_only,
            };
            for &oidx in output_indices {
                let cell = ctx.eval_node(oidx)?;
                if collect_branches {
                    branch_ids.union_assign(cell.branches);
                }
                outputs.insert(
                    self.nodes[oidx].id.clone(),
                    self.materialize_outcome(cell.outcome),
                );
            }
        }

        let mut defaulted = BTreeSet::new();
        for &ci in &scratch.defaulted_circs {
            defaulted.insert(self.circumstances[ci].name.clone());
        }
        for &pi in &scratch.defaulted_params {
            defaulted.insert(self.params[pi].name.clone());
        }

        let active_branches = if collect_branches {
            self.materialize_branches(&branch_ids)
        } else {
            BTreeSet::new()
        };

        Ok(SlimPointEval {
            outputs,
            defaulted,
            active_branches,
        })
    }
}

struct PlanCtx<'a> {
    plan: &'a EvalPlan,
    scratch: &'a mut EvalScratch,
    output_indices: &'a [usize],
    fired_only: bool,
}

#[inline]
fn scalar_cmp(lhs: Rational, op: CmpOp, rhs: Rational) -> bool {
    match op {
        CmpOp::Lt => lhs < rhs,
        CmpOp::Le => lhs <= rhs,
        CmpOp::Eq => lhs == rhs,
        CmpOp::Ge => lhs >= rhs,
        CmpOp::Gt => lhs > rhs,
    }
}

impl<'a> PlanCtx<'a> {
    #[inline]
    fn can_move_from_cache(&self, node_idx: usize) -> bool {
        self.plan.nodes[node_idx].ref_count <= 1 && !self.output_indices.contains(&node_idx)
    }

    #[inline]
    fn as_num(&self, v: PlanCellVal<PlanScalar>) -> Result<PlanCellVal<Rational>, CoreError> {
        let outcome = match v.outcome {
            Outcome::Determined(PlanScalar::Num(r)) => Outcome::Determined(r),
            Outcome::Determined(other) => {
                return Err(CoreError::TypeMismatch(format!(
                    "expected numeric value, got {}",
                    self.plan.materialize_scalar(other)
                )))
            }
            Outcome::Unresolved(m) => Outcome::Unresolved(m),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
        };
        Ok(PlanCellVal::with_provenance(
            outcome,
            v.branches,
            v.citations,
        ))
    }

    #[inline]
    fn num_to_val(v: PlanCellVal<Rational>) -> PlanCellVal<PlanScalar> {
        PlanCellVal::with_provenance(v.outcome.map(PlanScalar::Num), v.branches, v.citations)
    }

    fn eval_node(&mut self, node_idx: usize) -> Result<PlanCellVal<PlanScalar>, CoreError> {
        if self.scratch.node_cache[node_idx].is_some() {
            if self.can_move_from_cache(node_idx) {
                return Ok(self.scratch.node_cache[node_idx].take().unwrap());
            }
            return Ok(self.scratch.node_cache[node_idx].as_ref().unwrap().clone());
        }

        // Iteratively unwind unconditional leading `Ref` dependencies (e.g., 10k-100k sum chains)
        // in strict left-to-right post-order so evaluation uses O(1) Rust call stack depth.
        if !self.plan.nodes[node_idx].uncond_refs.is_empty() {
            self.pre_eval_uncond_chain(node_idx)?;
            if self.scratch.node_cache[node_idx].is_some() {
                if self.can_move_from_cache(node_idx) {
                    return Ok(self.scratch.node_cache[node_idx].take().unwrap());
                }
                return Ok(self.scratch.node_cache[node_idx].as_ref().unwrap().clone());
            }
        }

        self.eval_node_direct(node_idx)
    }

    fn pre_eval_uncond_chain(&mut self, root_idx: usize) -> Result<(), CoreError> {
        let base = self.scratch.work_stack.len();
        let epoch = self.scratch.next_epoch();
        self.scratch.work_stack.push((root_idx, false));
        while self.scratch.work_stack.len() > base {
            let (idx, expanded) = self.scratch.work_stack.pop().unwrap();
            if self.scratch.node_cache[idx].is_some() {
                continue;
            }
            if expanded {
                if idx != root_idx {
                    match self.eval_node_body(idx) {
                        Ok(cell) => self.store_node_cache(idx, cell),
                        Err(e) => {
                            self.scratch.work_stack.truncate(base);
                            return Err(e);
                        }
                    }
                }
                continue;
            }
            if self.scratch.visited_marks[idx] == epoch {
                continue;
            }
            self.scratch.visited_marks[idx] = epoch;
            self.scratch.work_stack.push((idx, true));
            let refs = &self.plan.nodes[idx].uncond_refs;
            for &dep in refs.iter().rev() {
                if self.scratch.node_cache[dep].is_none()
                    && self.scratch.visited_marks[dep] != epoch
                {
                    self.scratch.work_stack.push((dep, false));
                }
            }
        }
        Ok(())
    }

    #[inline]
    fn store_node_cache(&mut self, node_idx: usize, cell: PlanCellVal<PlanScalar>) {
        if self.scratch.node_cache[node_idx].is_none() {
            self.scratch.touched_nodes.push(node_idx);
        }
        self.scratch.node_cache[node_idx] = Some(cell);
    }

    fn eval_node_body(&mut self, node_idx: usize) -> Result<PlanCellVal<PlanScalar>, CoreError> {
        let node = &self.plan.nodes[node_idx];
        let mut cell = self.eval_expr(&node.expr)?;
        if !node.citations.is_empty() {
            cell.citations.union_borrow(&node.citations);
        }
        Ok(cell)
    }

    fn eval_node_direct(&mut self, node_idx: usize) -> Result<PlanCellVal<PlanScalar>, CoreError> {
        let cell = self.eval_node_body(node_idx)?;
        if self.can_move_from_cache(node_idx) {
            return Ok(cell);
        }
        self.store_node_cache(node_idx, cell.clone());
        Ok(cell)
    }

    fn settle(&mut self, args: &[PlanCond], settles: bool) -> Result<PlanCellVal<bool>, CoreError> {
        let mut acc: Option<PlanCellVal<bool>> = None;
        let mut refusals: Vec<CoreError> = Vec::new();
        for c in args {
            match self.eval_cond(c) {
                Ok(v) if plan_prunes(&v, settles) => return Ok(v),
                Ok(v) => {
                    acc = Some(match acc.take() {
                        None => v,
                        Some(held) => plan_settle_owned(held, v, settles),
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

    fn eval_cond(&mut self, cond: &PlanCond) -> Result<PlanCellVal<bool>, CoreError> {
        match cond {
            PlanCond::Cmp { op, lhs, rhs } => {
                let l_raw = self.eval_expr(lhs)?;
                let mut l = self.as_num(l_raw)?;
                let r_raw = self.eval_expr(rhs)?;
                let r = self.as_num(r_raw)?;
                l.branches.union_assign(r.branches);
                l.citations.union_assign(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |a, b| {
                    Ok::<bool, CoreError>(scalar_cmp(a, *op, b))
                })?;
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                ))
            }
            PlanCond::SymEq { expr, sym_id } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(PlanScalar::Sym(s)) => Outcome::Determined(s == *sym_id),
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            self.plan.materialize_scalar(other)
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    v.branches,
                    v.citations,
                ))
            }
            PlanCond::SymIn { expr, sym_ids } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(PlanScalar::Sym(s)) => {
                        Outcome::Determined(sym_ids.contains(&s))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected sym value, got {}",
                            self.plan.materialize_scalar(other)
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    v.branches,
                    v.citations,
                ))
            }
            PlanCond::HasTag { expr, tag_id } => {
                let v = self.eval_expr(expr)?;
                let outcome = match v.outcome {
                    Outcome::Determined(PlanScalar::Set(set)) => {
                        Outcome::Determined(set.contains(*tag_id))
                    }
                    Outcome::Determined(other) => {
                        return Err(CoreError::TypeMismatch(format!(
                            "expected set value for has_tag, got {}",
                            self.plan.materialize_scalar(other)
                        )))
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    v.branches,
                    v.citations,
                ))
            }
            PlanCond::CircumstanceEq { circ_idx, val_idx } => {
                match self.scratch.scalar_circs[*circ_idx] {
                    Some(actual) => Ok(PlanCellVal::new(Outcome::Determined(
                        Some(actual) == *val_idx,
                    ))),
                    None => Ok(PlanCellVal::new(Outcome::Unresolved(
                        self.plan.circumstances[*circ_idx].name.clone(),
                    ))),
                }
            }
            PlanCond::CircumstanceIn { circ_idx, val_set } => {
                match self.scratch.scalar_circs[*circ_idx] {
                    Some(actual) => Ok(PlanCellVal::new(Outcome::Determined(
                        val_set.contains(actual),
                    ))),
                    None => Ok(PlanCellVal::new(Outcome::Unresolved(
                        self.plan.circumstances[*circ_idx].name.clone(),
                    ))),
                }
            }
            PlanCond::MissingCirc(name) => Err(CoreError::InvalidInput(format!(
                "missing circumstance '{}'",
                name
            ))),
            PlanCond::SetIntersects { circ_idx, mask } => {
                match &self.scratch.set_circs[*circ_idx] {
                    Some(actual) => Ok(PlanCellVal::new(Outcome::Determined(
                        actual.intersects(mask),
                    ))),
                    None => Ok(PlanCellVal::new(Outcome::Unresolved(
                        self.plan.circumstances[*circ_idx].name.clone(),
                    ))),
                }
            }
            PlanCond::SetContains {
                circ_idx,
                mask,
                impossible,
            } => match &self.scratch.set_circs[*circ_idx] {
                Some(actual) => Ok(PlanCellVal::new(Outcome::Determined(
                    !*impossible && actual.is_superset_of(mask),
                ))),
                None => Ok(PlanCellVal::new(Outcome::Unresolved(
                    self.plan.circumstances[*circ_idx].name.clone(),
                ))),
            },
            PlanCond::SetSubset { circ_idx, mask } => match &self.scratch.set_circs[*circ_idx] {
                Some(actual) => Ok(PlanCellVal::new(Outcome::Determined(
                    mask.is_superset_of(actual),
                ))),
                None => Ok(PlanCellVal::new(Outcome::Unresolved(
                    self.plan.circumstances[*circ_idx].name.clone(),
                ))),
            },
            PlanCond::MissingSetCirc(name) => Err(CoreError::InvalidInput(format!(
                "missing set circumstance '{}'",
                name
            ))),
            PlanCond::ParamMissing { param_idx } => {
                let missing = match *param_idx {
                    Some(pi) => self.scratch.params[pi].is_none(),
                    None => true,
                };
                Ok(PlanCellVal::new(Outcome::Determined(missing)))
            }
            PlanCond::And(args) => self.settle(args, false),
            PlanCond::Or(args) => self.settle(args, true),
            PlanCond::Not(inner) => {
                let mut v = self.eval_cond(inner)?;
                v.outcome = v.outcome.map(|b| !b);
                Ok(v)
            }
        }
    }

    fn eval_first_match(
        &mut self,
        default_branch: Option<u32>,
        cases: &[PlanMatchCase],
        default_expr: &PlanExpr,
    ) -> Result<PlanCellVal<PlanScalar>, CoreError> {
        let mut branches = IdSet::Empty;
        let mut citations = IdSet::Empty;
        for case in cases {
            let cond = self.eval_cond(&case.cond)?;
            branches.union_assign(cond.branches);
            citations.union_assign(cond.citations);
            match cond.outcome {
                Outcome::Determined(true) => {
                    let mut chosen = self.eval_expr(&case.then_expr)?;
                    branches.union_assign(chosen.branches);
                    citations.union_assign(chosen.citations);
                    branches.insert(case.branch);
                    chosen.branches = branches;
                    chosen.citations = citations;
                    return Ok(chosen);
                }
                Outcome::Determined(false) => {}
                Outcome::Unresolved(m) => {
                    return Ok(PlanCellVal::with_provenance(
                        Outcome::Unresolved(m),
                        branches,
                        citations,
                    ));
                }
                Outcome::OutsideScope(b) => {
                    return Ok(PlanCellVal::with_provenance(
                        Outcome::OutsideScope(b),
                        branches,
                        citations,
                    ));
                }
            }
        }
        let mut def = self.eval_expr(default_expr)?;
        branches.union_assign(def.branches);
        citations.union_assign(def.citations);
        if let Some(b) = default_branch {
            branches.insert(b);
        }
        def.branches = branches;
        def.citations = citations;
        Ok(def)
    }

    fn eval_expr(&mut self, expr: &PlanExpr) -> Result<PlanCellVal<PlanScalar>, CoreError> {
        match expr {
            PlanExpr::Const(r) => Ok(PlanCellVal::new(Outcome::Determined(PlanScalar::Num(*r)))),
            PlanExpr::Sym(id) => Ok(PlanCellVal::new(Outcome::Determined(PlanScalar::Sym(*id)))),
            PlanExpr::Tags(ids) => Ok(PlanCellVal::new(Outcome::Determined(PlanScalar::Set(
                ids.clone(),
            )))),
            PlanExpr::Param { param_idx, name } => {
                match param_idx.and_then(|pi| self.scratch.params[pi]) {
                    Some(v) => Ok(PlanCellVal::new(Outcome::Determined(PlanScalar::Num(v)))),
                    None => Ok(PlanCellVal::new(Outcome::Unresolved(name.clone()))),
                }
            }
            PlanExpr::Ref(idx) => self.eval_node(*idx),
            PlanExpr::MissingRef(id) => Err(CoreError::Internal(format!("unknown node '{}'", id))),
            PlanExpr::Add(a, b) => {
                let l_raw = self.eval_expr(a)?;
                let mut l = self.as_num(l_raw)?;
                let r_raw = self.eval_expr(b)?;
                let r = self.as_num(r_raw)?;
                l.branches.union_assign(r.branches);
                l.citations.union_assign(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_add(y)?)
                })?;
                Ok(Self::num_to_val(PlanCellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            PlanExpr::Sub(a, b) => {
                let l_raw = self.eval_expr(a)?;
                let mut l = self.as_num(l_raw)?;
                let r_raw = self.eval_expr(b)?;
                let r = self.as_num(r_raw)?;
                l.branches.union_assign(r.branches);
                l.citations.union_assign(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_sub(y)?)
                })?;
                Ok(Self::num_to_val(PlanCellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            PlanExpr::Scale { factor, expr } => {
                let inner_raw = self.eval_expr(expr)?;
                let inner = self.as_num(inner_raw)?;
                let outcome = inner
                    .outcome
                    .try_map(|r| Ok::<Rational, CoreError>(r.checked_mul(*factor)?))?;
                Ok(Self::num_to_val(PlanCellVal::with_provenance(
                    outcome,
                    inner.branches,
                    inner.citations,
                )))
            }
            PlanExpr::Mul(a, b) => {
                let l_raw = self.eval_expr(a)?;
                let mut l = self.as_num(l_raw)?;
                let r_raw = self.eval_expr(b)?;
                let r = self.as_num(r_raw)?;
                l.branches.union_assign(r.branches);
                l.citations.union_assign(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| {
                    Ok::<Rational, CoreError>(x.checked_mul(y)?)
                })?;
                Ok(Self::num_to_val(PlanCellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                )))
            }
            PlanExpr::Min(args) => {
                let first_raw = self.eval_expr(&args[0])?;
                let mut acc = self.as_num(first_raw)?;
                for e in &args[1..] {
                    let rhs_raw = self.eval_expr(e)?;
                    let rhs = self.as_num(rhs_raw)?;
                    acc.branches.union_assign(rhs.branches);
                    acc.citations.union_assign(rhs.citations);
                    acc.outcome = Outcome::combine(acc.outcome, rhs.outcome, |x, y| {
                        Ok::<Rational, CoreError>(x.min(y))
                    })?;
                }
                Ok(Self::num_to_val(acc))
            }
            PlanExpr::Max(args) => {
                let first_raw = self.eval_expr(&args[0])?;
                let mut acc = self.as_num(first_raw)?;
                for e in &args[1..] {
                    let rhs_raw = self.eval_expr(e)?;
                    let rhs = self.as_num(rhs_raw)?;
                    acc.branches.union_assign(rhs.branches);
                    acc.citations.union_assign(rhs.citations);
                    acc.outcome = Outcome::combine(acc.outcome, rhs.outcome, |x, y| {
                        Ok::<Rational, CoreError>(x.max(y))
                    })?;
                }
                Ok(Self::num_to_val(acc))
            }
            PlanExpr::Clamp { expr, min, max } => {
                let inner_raw = self.eval_expr(expr)?;
                let inner = self.as_num(inner_raw)?;
                let outcome = inner.outcome.map(|x| x.max(*min).min(*max));
                Ok(Self::num_to_val(PlanCellVal::with_provenance(
                    outcome,
                    inner.branches,
                    inner.citations,
                )))
            }
            PlanExpr::TagIf {
                on_branch,
                off_branch,
                cond,
                tag_id,
            } => {
                let mut c = self.eval_cond(cond)?;
                match c.outcome {
                    Outcome::Determined(true) => {
                        if let Some(b) = on_branch {
                            c.branches.insert(*b);
                        }
                        Ok(PlanCellVal::with_provenance(
                            Outcome::Determined(PlanScalar::Set(IdSet::singleton(*tag_id))),
                            c.branches,
                            c.citations,
                        ))
                    }
                    Outcome::Determined(false) => {
                        if self.fired_only {
                            // M12 §3.7: a tag rule that did not fire leaves zero branch labels.
                            Ok(PlanCellVal::with_provenance(
                                Outcome::Determined(PlanScalar::Set(IdSet::Empty)),
                                IdSet::Empty,
                                c.citations,
                            ))
                        } else {
                            if let Some(b) = off_branch {
                                c.branches.insert(*b);
                            }
                            Ok(PlanCellVal::with_provenance(
                                Outcome::Determined(PlanScalar::Set(IdSet::Empty)),
                                c.branches,
                                c.citations,
                            ))
                        }
                    }
                    Outcome::Unresolved(m) => Ok(PlanCellVal::with_provenance(
                        Outcome::Unresolved(m),
                        c.branches,
                        c.citations,
                    )),
                    Outcome::OutsideScope(b) => Ok(PlanCellVal::with_provenance(
                        Outcome::OutsideScope(b),
                        c.branches,
                        c.citations,
                    )),
                }
            }
            PlanExpr::SetUnion(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    let rhs = self.eval_expr(e)?;
                    acc.branches.union_assign(rhs.branches);
                    acc.citations.union_assign(rhs.citations);
                    acc.outcome =
                        Outcome::combine(acc.outcome, rhs.outcome, |x, y| match (x, y) {
                            (PlanScalar::Set(mut sa), PlanScalar::Set(sb)) => {
                                sa.union_assign(sb);
                                Ok(PlanScalar::Set(sa))
                            }
                            (lx, ly) => Err(CoreError::TypeMismatch(format!(
                                "set_union expects set operands, got {} and {}",
                                self.plan.materialize_scalar(lx),
                                self.plan.materialize_scalar(ly)
                            ))),
                        })?;
                }
                Ok(acc)
            }
            PlanExpr::SetDiff(a, b) => {
                let mut l = self.eval_expr(a)?;
                let r = self.eval_expr(b)?;
                l.branches.union_assign(r.branches);
                l.citations.union_assign(r.citations);
                let outcome = Outcome::combine(l.outcome, r.outcome, |x, y| match (x, y) {
                    (PlanScalar::Set(sa), PlanScalar::Set(sb)) => {
                        Ok(PlanScalar::Set(sa.difference(&sb)))
                    }
                    (lx, ly) => Err(CoreError::TypeMismatch(format!(
                        "set_diff expects set operands, got {} and {}",
                        self.plan.materialize_scalar(lx),
                        self.plan.materialize_scalar(ly)
                    ))),
                })?;
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    l.branches,
                    l.citations,
                ))
            }
            PlanExpr::When {
                then_branch,
                else_branch,
                cond,
                then_expr,
                else_expr,
            } => {
                let mut c = self.eval_cond(cond)?;
                match c.outcome {
                    Outcome::Determined(true) => {
                        let mut t = self.eval_expr(then_expr)?;
                        c.branches.union_assign(t.branches);
                        c.citations.union_assign(t.citations);
                        if let Some(b) = then_branch {
                            c.branches.insert(*b);
                        }
                        t.branches = c.branches;
                        t.citations = c.citations;
                        Ok(t)
                    }
                    Outcome::Determined(false) => {
                        let mut e = self.eval_expr(else_expr)?;
                        c.branches.union_assign(e.branches);
                        c.citations.union_assign(e.citations);
                        if let Some(b) = else_branch {
                            c.branches.insert(*b);
                        }
                        e.branches = c.branches;
                        e.citations = c.citations;
                        Ok(e)
                    }
                    Outcome::Unresolved(m) => Ok(PlanCellVal::with_provenance(
                        Outcome::Unresolved(m),
                        c.branches,
                        c.citations,
                    )),
                    Outcome::OutsideScope(b) => Ok(PlanCellVal::with_provenance(
                        Outcome::OutsideScope(b),
                        c.branches,
                        c.citations,
                    )),
                }
            }
            PlanExpr::FirstMatch {
                default_branch,
                cases,
                default_expr,
            } => self.eval_first_match(*default_branch, cases, default_expr),
            PlanExpr::Brackets {
                zero_branch,
                capped_branch,
                input,
                tiers,
            } => {
                let inp_raw = self.eval_expr(input)?;
                let mut inp = self.as_num(inp_raw)?;
                let outcome = match inp.outcome {
                    Outcome::Determined(u_val) => {
                        if u_val <= Rational::ZERO {
                            if let Some(b) = zero_branch {
                                inp.branches.insert(*b);
                            }
                            Outcome::Determined(PlanScalar::Num(Rational::ZERO))
                        } else {
                            let mut prev_cap = Rational::ZERO;
                            let mut accum_tax = Rational::ZERO;
                            let mut matched_val: Option<Rational> = None;
                            for t in tiers {
                                let in_tier = match t.up_to {
                                    Some(cap) => u_val > prev_cap && u_val <= cap,
                                    None => u_val > prev_cap,
                                };
                                if in_tier {
                                    if let Some(b) = t.branch {
                                        inp.branches.insert(b);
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
                                    if let Some(b) = capped_branch {
                                        inp.branches.insert(*b);
                                    }
                                    accum_tax
                                }
                            };
                            Outcome::Determined(PlanScalar::Num(res))
                        }
                    }
                    Outcome::Unresolved(m) => Outcome::Unresolved(m),
                    Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                };
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    inp.branches,
                    inp.citations,
                ))
            }
            PlanExpr::LinearPhaseout {
                full_branch,
                exhausted_branch,
                phaseout_branch,
                base,
                metric,
                start,
                end,
            } => {
                let b_raw = self.eval_expr(base)?;
                let mut b = self.as_num(b_raw)?;
                let m_raw = self.eval_expr(metric)?;
                let m = self.as_num(m_raw)?;
                b.branches.union_assign(m.branches);
                b.citations.union_assign(m.citations);
                let width = end.checked_sub(*start)?;
                let outcome = match (b.outcome, m.outcome) {
                    (Outcome::Determined(fb), Outcome::Determined(fm)) => {
                        if fm <= *start {
                            if let Some(br) = full_branch {
                                b.branches.insert(*br);
                            }
                            Outcome::Determined(PlanScalar::Num(fb))
                        } else if fm >= *end {
                            if let Some(br) = exhausted_branch {
                                b.branches.insert(*br);
                            }
                            Outcome::Determined(PlanScalar::Num(Rational::ZERO))
                        } else {
                            if let Some(br) = phaseout_branch {
                                b.branches.insert(*br);
                            }
                            let rem = end.checked_sub(fm)?;
                            let frac = rem.checked_div(width)?;
                            Outcome::Determined(PlanScalar::Num(fb.checked_mul(frac)?))
                        }
                    }
                    (oa, ob) => Outcome::combine(oa, ob, |x, _| {
                        Ok::<PlanScalar, CoreError>(PlanScalar::Num(x))
                    })?,
                };
                Ok(PlanCellVal::with_provenance(
                    outcome,
                    b.branches,
                    b.citations,
                ))
            }
            PlanExpr::Unresolved(m) => Ok(PlanCellVal::new(Outcome::Unresolved(m.clone()))),
            PlanExpr::OutsideScope(b) => Ok(PlanCellVal::new(Outcome::OutsideScope(b.clone()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graphula_ir::{NodeDef, ParamDef, ValueType, SCHEMA_V1};

    #[test]
    fn idset_cmp_lex_matches_btreeset_exhaustively_across_variants() {
        let samples: Vec<Vec<u32>> = vec![
            vec![],
            vec![0],
            vec![1],
            vec![0, 1],
            vec![0, 2],
            vec![1, 2],
            vec![0, 1, 3],
            vec![0, 1, 2, 3],
            vec![63, 64, 127],
            vec![127],
            vec![128],
            vec![129],
            vec![0, 128],
            vec![1, 128],
            vec![127, 128],
            vec![128, 129],
            vec![0, 5, 128, 300],
            vec![0, 5, 127, 300],
        ];
        for a in &samples {
            for b in &samples {
                let ia = IdSet::from_ids(a.iter().copied());
                let ib = IdSet::from_ids(b.iter().copied());
                let ba: BTreeSet<u32> = a.iter().copied().collect();
                let bb: BTreeSet<u32> = b.iter().copied().collect();
                assert_eq!(
                    ia.cmp_lex(&ib),
                    ba.cmp(&bb),
                    "cmp_lex mismatch for {:?} vs {:?}",
                    a,
                    b
                );
                assert_eq!(ia.len(), ba.len());
                assert_eq!(ia.is_empty(), ba.is_empty());
                assert_eq!(ia.intersects(&ib), !ba.is_disjoint(&bb));
                assert_eq!(ia.is_superset_of(&ib), ba.is_superset(&bb));
                let mut u = ia.clone();
                u.union_assign(ib.clone());
                let bu: BTreeSet<u32> = ba.union(&bb).copied().collect();
                let u_vec: Vec<u32> = u.iter().collect();
                let bu_vec: Vec<u32> = bu.into_iter().collect();
                assert_eq!(u_vec, bu_vec);
                let diff: Vec<u32> = ia.difference(&ib).iter().collect();
                let bdiff: Vec<u32> = ba.difference(&bb).copied().collect();
                assert_eq!(diff, bdiff);
            }
        }
    }

    #[test]
    fn eval_plan_handles_10000_rule_chain_in_linear_time_and_matches_exact_count() {
        let n = 10_000usize;
        let mut nodes = Vec::with_capacity(2 * n);
        for i in 0..n {
            let expr = Expr::When {
                label: Some(format!("r{}", i)),
                cond: Condition::Cmp {
                    op: CmpOp::Ge,
                    lhs: Box::new(Expr::Param("x".to_string())),
                    rhs: Box::new(Expr::Const(Rational::from_int(i as i128))),
                },
                then_expr: Box::new(Expr::Const(Rational::ONE)),
                else_expr: Box::new(Expr::Const(Rational::ZERO)),
            };
            nodes.push(NodeDef {
                id: format!("r{}", i),
                description: None,
                citations: vec![],
                expr,
                value_type: ValueType::Num,
            });
        }
        nodes.push(NodeDef {
            id: "s0".to_string(),
            description: None,
            citations: vec![],
            expr: Expr::Ref("r0".to_string()),
            value_type: ValueType::Num,
        });
        for i in 1..n {
            nodes.push(NodeDef {
                id: format!("s{}", i),
                description: None,
                citations: vec![],
                expr: Expr::Add(
                    Box::new(Expr::Ref(format!("s{}", i - 1))),
                    Box::new(Expr::Ref(format!("r{}", i))),
                ),
                value_type: ValueType::Num,
            });
        }
        let graph = FormulaGraph {
            schema: SCHEMA_V1.to_string(),
            id: "bench-10k".to_string(),
            title: "10k threshold rules".to_string(),
            description: None,
            domain: None,
            params: vec![ParamDef {
                name: "x".to_string(),
                unit: None,
                min: Some(Rational::ZERO),
                max: Some(Rational::from_int(n as i128)),
                default: Some(Rational::from_int(4321)),
            }],
            circumstances: vec![],
            nodes,
        };

        let plan = EvalPlan::compile(&graph).unwrap();
        let outs = plan
            .select_output_indices(&[format!("s{}", n - 1)])
            .unwrap();
        let mut scratch = EvalScratch::new();
        let pt = plan
            .eval_point(&StateInput::default(), &outs, &mut scratch)
            .unwrap();
        assert_eq!(
            pt.outputs[&format!("s{}", n - 1)],
            Outcome::Determined(ScalarValue::Num(Rational::from_int(4322)))
        );
        assert_eq!(pt.active_branches.len(), n);
    }

    #[test]
    fn eval_plan_matches_legacy_point_ctx_across_fixtures_and_edge_cases() {
        use crate::analysis::parse_batch_jsonl;
        use crate::engine::{eval_point, eval_point_legacy};

        let fixtures: &[(&str, &[&str])] = &[
            (
                include_str!("../../../fixtures/us-tax-2024.json"),
                &[
                    "total_tax",
                    "net_cash",
                    "savers_credit_cliff",
                    "roth_ira_limit",
                ],
            ),
            (
                include_str!("../../../fixtures/derived-categorization.json"),
                &["composite_risk", "verdict", "tags"],
            ),
            (
                include_str!("../../../fixtures/cited-reference-pack.json"),
                &["total_tax", "marginal_rate_pct", "niit_tax"],
            ),
        ];
        for (raw, outs) in fixtures {
            let g = FormulaGraph::from_json_str(raw).unwrap();
            let out_ids: Vec<String> = outs.iter().map(|s| s.to_string()).collect();
            for strict in [false, true] {
                let st = StateInput {
                    strict_missing: strict,
                    ..StateInput::default()
                };
                let got = eval_point(&g, &st, None, &out_ids);
                let want = eval_point_legacy(&g, &st, &out_ids);
                assert_eq!(
                    got, want,
                    "mismatch on fixture {} (strict={})",
                    g.id, strict
                );
            }
        }

        // Check every record in web-categorization-sample.jsonl against both v1 and v2 graphs.
        let web_v1 =
            FormulaGraph::from_json_str(include_str!("../../../fixtures/web-categorization.json"))
                .unwrap();
        let web_v2 = FormulaGraph::from_json_str(include_str!(
            "../../../fixtures/web-categorization-v2.json"
        ))
        .unwrap();
        let recs = parse_batch_jsonl(include_str!(
            "../../../fixtures/web-categorization-sample.jsonl"
        ))
        .unwrap();
        let web_outs = vec![
            "risk_score".to_string(),
            "content_category".to_string(),
            "action".to_string(),
        ];
        for g in [&web_v1, &web_v2] {
            let plan = EvalPlan::compile(g).unwrap();
            let oidx = plan.select_output_indices(&web_outs).unwrap();
            let mut scratch = EvalScratch::new();
            for rec in &recs {
                let got = plan.eval_point(&rec.state, &oidx, &mut scratch).unwrap();
                let want = eval_point_legacy(g, &rec.state, &web_outs).unwrap();
                assert_eq!(got, want, "mismatch on {} record {}", g.id, rec.id);
            }
        }

        // Check set-valued circumstances, set_diff, has_tag, sym_in, and settling ties.
        let set_graph = FormulaGraph::from_json_str(r#"{
            "schema": "graphula/v1",
            "id": "set-parity",
            "title": "Set and Tie Parity",
            "params": [{"name": "x", "min": "0", "max": "100", "default": "50"}],
            "circumstances": [
                {"name": "scopes", "kind": "set", "values": ["web", "pay", "admin", "audit"], "default": ["web"]}
            ],
            "nodes": [
                {"id": "base_tags", "citations": ["C1"], "expr": {"op": "tags", "values": ["a", "b"]}},
                {"id": "drop_tags", "expr": {"op": "tag_if", "label": "is_pay", "cond": {"op": "set_intersects", "name": "scopes", "values": ["pay"]}, "tag": "b"}},
                {"id": "net_tags", "expr": {"op": "set_diff", "lhs": {"op": "ref", "node": "base_tags"}, "rhs": {"op": "ref", "node": "drop_tags"}}},
                {"id": "tier", "citations": ["C2"], "expr": {
                    "op": "first_match",
                    "label": "tier",
                    "cases": [
                        {"name": "admin_all", "cond": {"op": "set_contains", "name": "scopes", "values": ["admin", "audit"]}, "then": {"op": "sym", "value": "privileged"}},
                        {"name": "web_only", "cond": {"op": "set_subset", "name": "scopes", "values": ["web"]}, "then": {"op": "sym", "value": "minimal"}},
                        {"name": "has_a", "cond": {"op": "has_tag", "expr": {"op": "ref", "node": "net_tags"}, "tag": "a"}, "then": {"op": "sym", "value": "standard"}}
                    ],
                    "default": {"op": "sym", "value": "other"}
                }},
                {"id": "gate", "expr": {
                    "op": "when",
                    "label": "gate",
                    "cond": {"op": "and", "args": [
                        {"op": "sym_in", "expr": {"op": "ref", "node": "tier"}, "values": ["privileged", "standard"]},
                        {"op": "cmp", "cmp": ">=", "lhs": {"op": "param", "name": "x"}, "rhs": {"op": "const", "value": "20"}}
                    ]},
                    "then": {"op": "clamp", "expr": {"op": "param", "name": "x"}, "min": "10", "max": "80"},
                    "else": {"op": "const", "value": "0"}
                }}
            ]
        }"#).unwrap();
        let set_outs = vec![
            "net_tags".to_string(),
            "tier".to_string(),
            "gate".to_string(),
        ];
        for members in [
            vec![],
            vec!["web"],
            vec!["web", "pay"],
            vec!["admin", "audit"],
            vec!["pay", "admin"],
        ] {
            let mut st = StateInput::default();
            st.set_circumstances.insert(
                "scopes".to_string(),
                members.into_iter().map(str::to_string).collect(),
            );
            let got = eval_point(&set_graph, &st, None, &set_outs).unwrap();
            let want = eval_point_legacy(&set_graph, &st, &set_outs).unwrap();
            assert_eq!(got, want);
        }
        let mut st_missing = StateInput::default();
        st_missing
            .missing_circumstances
            .insert("scopes".to_string());
        assert_eq!(
            eval_point(&set_graph, &st_missing, None, &set_outs).unwrap(),
            eval_point_legacy(&set_graph, &st_missing, &set_outs).unwrap()
        );
    }
}
