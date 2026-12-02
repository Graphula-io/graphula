use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use graphula_ir::{CmpOp, Outcome, Rational, RationalError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    Rational(RationalError),
    NonAffineSweep(String),
    InvalidRange(String),
    InvalidInput(String),
    TypeMismatch(String),
    CellLimitExceeded(usize),
    Oracle(String),
    Internal(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Rational(e) => write!(f, "{}", e),
            CoreError::NonAffineSweep(s) => write!(f, "non-affine sweep expression: {}", s),
            CoreError::InvalidRange(s) => write!(f, "invalid sweep range: {}", s),
            CoreError::InvalidInput(s) => write!(f, "invalid input: {}", s),
            CoreError::TypeMismatch(s) => write!(f, "runtime type mismatch: {}", s),
            CoreError::CellLimitExceeded(max) => {
                write!(f, "discretization exceeded maximum cell limit ({})", max)
            }
            CoreError::Oracle(s) => write!(f, "oracle error: {}", s),
            CoreError::Internal(s) => write!(f, "internal engine error: {}", s),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<RationalError> for CoreError {
    fn from(e: RationalError) -> Self {
        CoreError::Rational(e)
    }
}

/// Concrete typed value produced at a single point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScalarValue {
    Num(Rational),
    Sym(String),
    Set(BTreeSet<String>),
}

impl fmt::Display for ScalarValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScalarValue::Num(r) => write!(f, "{}", r),
            ScalarValue::Sym(s) => write!(f, "\"{}\"", s),
            ScalarValue::Set(set) => {
                let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
                write!(f, "{{{}}}", items.join(", "))
            }
        }
    }
}

/// Exact interval over rationals with open/closed endpoint semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interval {
    pub lo: Rational,
    pub lo_inc: bool,
    pub hi: Rational,
    pub hi_inc: bool,
}

impl Interval {
    pub fn closed(lo: Rational, hi: Rational) -> Result<Self, CoreError> {
        if lo > hi {
            return Err(CoreError::InvalidRange(format!(
                "min ({}) exceeds max ({})",
                lo, hi
            )));
        }
        Ok(Self {
            lo,
            lo_inc: true,
            hi,
            hi_inc: true,
        })
    }

    pub fn point(x: Rational) -> Self {
        Self {
            lo: x,
            lo_inc: true,
            hi: x,
            hi_inc: true,
        }
    }

    pub fn open(lo: Rational, hi: Rational) -> Self {
        debug_assert!(lo < hi);
        Self {
            lo,
            lo_inc: false,
            hi,
            hi_inc: false,
        }
    }

    pub fn is_point(&self) -> bool {
        self.lo == self.hi && self.lo_inc && self.hi_inc
    }

    pub fn contains(&self, x: Rational) -> bool {
        let lower_ok = if self.lo_inc {
            x >= self.lo
        } else {
            x > self.lo
        };
        let upper_ok = if self.hi_inc {
            x <= self.hi
        } else {
            x < self.hi
        };
        lower_ok && upper_ok
    }

    pub fn covers_open(&self, a: Rational, b: Rational) -> bool {
        self.lo <= a && b <= self.hi
    }

    pub fn midpoint(&self) -> Result<Rational, CoreError> {
        let sum = self.lo.checked_add(self.hi)?;
        Ok(sum.checked_div(Rational::from_int(2))?)
    }

    pub fn to_notation(&self) -> String {
        let lb = if self.lo_inc { '[' } else { '(' };
        let rb = if self.hi_inc { ']' } else { ')' };
        format!("{}{}, {}{}", lb, self.lo, self.hi, rb)
    }
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_notation())
    }
}

/// Exact 1D affine function `slope * x + intercept` over rationals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affine {
    pub slope: Rational,
    pub intercept: Rational,
}

impl Affine {
    pub fn constant(c: Rational) -> Self {
        Self {
            slope: Rational::ZERO,
            intercept: c,
        }
    }

    pub fn identity() -> Self {
        Self {
            slope: Rational::ONE,
            intercept: Rational::ZERO,
        }
    }

    pub fn eval(self, x: Rational) -> Result<Rational, CoreError> {
        let mx = self.slope.checked_mul(x)?;
        Ok(mx.checked_add(self.intercept)?)
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, CoreError> {
        Ok(Self {
            slope: self.slope.checked_add(rhs.slope)?,
            intercept: self.intercept.checked_add(rhs.intercept)?,
        })
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, CoreError> {
        Ok(Self {
            slope: self.slope.checked_sub(rhs.slope)?,
            intercept: self.intercept.checked_sub(rhs.intercept)?,
        })
    }

    pub fn checked_scale(self, factor: Rational) -> Result<Self, CoreError> {
        Ok(Self {
            slope: self.slope.checked_mul(factor)?,
            intercept: self.intercept.checked_mul(factor)?,
        })
    }

    pub fn checked_mul_affine(self, rhs: Self) -> Result<Self, CoreError> {
        if self.slope.is_zero() {
            rhs.checked_scale(self.intercept)
        } else if rhs.slope.is_zero() {
            self.checked_scale(rhs.intercept)
        } else {
            Err(CoreError::NonAffineSweep(
                "multiplying two expressions that both depend on the active sweep axis is not supported"
                    .to_string(),
            ))
        }
    }

    pub fn to_formula_string(self, var: &str) -> String {
        if self.slope.is_zero() {
            return self.intercept.to_exact_string();
        }
        let slope_part = if self.slope == Rational::ONE {
            var.to_string()
        } else if self.slope == Rational::from_int(-1) {
            format!("-{}", var)
        } else {
            format!("{}*{}", self.slope.to_exact_string(), var)
        };
        if self.intercept.is_zero() {
            slope_part
        } else if self.intercept.is_positive() {
            format!("{} + {}", slope_part, self.intercept.to_exact_string())
        } else {
            let abs = self
                .intercept
                .checked_abs()
                .map(|r| r.to_exact_string())
                .unwrap_or_else(|_| self.intercept.to_exact_string());
            format!("{} - {}", slope_part, abs)
        }
    }
}

impl fmt::Display for Affine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_formula_string("x"))
    }
}

/// Typed cell formula carried in 1D regime partitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellFormula {
    Num(Affine),
    Sym(String),
    Set(BTreeSet<String>),
}

impl CellFormula {
    pub fn eval_at(&self, x: Rational) -> Result<ScalarValue, CoreError> {
        match self {
            CellFormula::Num(aff) => Ok(ScalarValue::Num(aff.eval(x)?)),
            CellFormula::Sym(s) => Ok(ScalarValue::Sym(s.clone())),
            CellFormula::Set(set) => Ok(ScalarValue::Set(set.clone())),
        }
    }

    pub fn to_formula_string(&self, var: &str) -> String {
        match self {
            CellFormula::Num(aff) => aff.to_formula_string(var),
            CellFormula::Sym(s) => format!("\"{}\"", s),
            CellFormula::Set(set) => {
                let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }
}

impl fmt::Display for CellFormula {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_formula_string("x"))
    }
}

/// Payload carried by every regime segment: outcome + adapted active branch/citation provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellVal<T> {
    pub outcome: Outcome<T>,
    pub branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

impl<T> CellVal<T> {
    pub fn new(outcome: Outcome<T>) -> Self {
        Self {
            outcome,
            branches: BTreeSet::new(),
            citations: BTreeSet::new(),
        }
    }

    pub fn with_provenance(
        outcome: Outcome<T>,
        branches: BTreeSet<String>,
        citations: BTreeSet<String>,
    ) -> Self {
        Self {
            outcome,
            branches,
            citations,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment<T> {
    pub interval: Interval,
    pub value: T,
}

/// Exact piecewise partition over `[lo, hi]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pwa<T> {
    pub lo: Rational,
    pub hi: Rational,
    pub segments: Vec<Segment<T>>,
}

impl<T: Clone + Eq> Pwa<T> {
    pub fn constant_over(lo: Rational, hi: Rational, value: T) -> Result<Self, CoreError> {
        let interval = Interval::closed(lo, hi)?;
        Ok(Self {
            lo,
            hi,
            segments: vec![Segment { interval, value }],
        })
    }

    pub fn lookup_atom(&self, atom: Interval) -> Result<&T, CoreError> {
        if atom.is_point() {
            self.segments
                .iter()
                .find(|s| s.interval.contains(atom.lo))
                .map(|s| &s.value)
                .ok_or_else(|| {
                    CoreError::Internal(format!("point {} not covered by partition", atom.lo))
                })
        } else {
            self.segments
                .iter()
                .find(|s| s.interval.covers_open(atom.lo, atom.hi))
                .map(|s| &s.value)
                .ok_or_else(|| {
                    CoreError::Internal(format!("interval {} not covered by partition", atom))
                })
        }
    }

    pub fn coalesce(self) -> Self {
        let mut out: Vec<Segment<T>> = Vec::with_capacity(self.segments.len());
        for seg in self.segments {
            if let Some(last) = out.last_mut() {
                if last.value == seg.value
                    && last.interval.hi == seg.interval.lo
                    && (last.interval.hi_inc || seg.interval.lo_inc)
                {
                    last.interval.hi = seg.interval.hi;
                    last.interval.hi_inc = seg.interval.hi_inc;
                    continue;
                }
            }
            out.push(seg);
        }
        Self {
            lo: self.lo,
            hi: self.hi,
            segments: out,
        }
    }
}

/// Builds elementary covering atoms `[t0,t0], (t0,t1), [t1,t1], ..., [tk,tk]` across `[lo, hi]`.
pub fn build_atoms(points: BTreeSet<Rational>, lo: Rational, hi: Rational) -> Vec<Interval> {
    let mut pts: Vec<Rational> = points
        .into_iter()
        .filter(|p| *p >= lo && *p <= hi)
        .collect();
    if pts.first() != Some(&lo) {
        pts.insert(0, lo);
    }
    if pts.last() != Some(&hi) {
        pts.push(hi);
    }
    let mut atoms = Vec::with_capacity(pts.len() * 2);
    for (idx, p) in pts.iter().enumerate() {
        atoms.push(Interval::point(*p));
        if let Some(next) = pts.get(idx + 1) {
            if *p < *next {
                atoms.push(Interval::open(*p, *next));
            }
        }
    }
    atoms
}

pub fn collect_split_points_two<A, B>(a: &Pwa<A>, b: &Pwa<B>) -> BTreeSet<Rational> {
    let mut pts = BTreeSet::new();
    pts.insert(a.lo);
    pts.insert(a.hi);
    for s in &a.segments {
        pts.insert(s.interval.lo);
        pts.insert(s.interval.hi);
    }
    for s in &b.segments {
        pts.insert(s.interval.lo);
        pts.insert(s.interval.hi);
    }
    pts
}

pub fn combine_pwa<A, B, C, F>(a: &Pwa<A>, b: &Pwa<B>, mut f: F) -> Result<Pwa<C>, CoreError>
where
    A: Clone + Eq,
    B: Clone + Eq,
    C: Clone + Eq,
    F: FnMut(Interval, &A, &B) -> Result<Vec<Segment<C>>, CoreError>,
{
    let pts = collect_split_points_two(a, b);
    let atoms = build_atoms(pts, a.lo, a.hi);
    let mut segments = Vec::with_capacity(atoms.len());
    for atom in atoms {
        let va = a.lookup_atom(atom)?;
        let vb = b.lookup_atom(atom)?;
        segments.extend(f(atom, va, vb)?);
    }
    Ok(Pwa {
        lo: a.lo,
        hi: a.hi,
        segments,
    }
    .coalesce())
}

pub type PwaNum = Pwa<CellVal<Affine>>;
pub type PwaVal = Pwa<CellVal<CellFormula>>;
pub type PwaBool = Pwa<CellVal<bool>>;

fn merge_meta<A, B>(a: &CellVal<A>, b: &CellVal<B>) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut branches = a.branches.clone();
    branches.extend(b.branches.iter().cloned());
    let mut citations = a.citations.clone();
    citations.extend(b.citations.iter().cloned());
    (branches, citations)
}

pub fn pwa_num_to_val(p: PwaNum) -> PwaVal {
    Pwa {
        lo: p.lo,
        hi: p.hi,
        segments: p
            .segments
            .into_iter()
            .map(|s| Segment {
                interval: s.interval,
                value: CellVal::with_provenance(
                    s.value.outcome.map(CellFormula::Num),
                    s.value.branches,
                    s.value.citations,
                ),
            })
            .collect(),
    }
}

pub fn pwa_val_as_num(p: &PwaVal) -> Result<PwaNum, CoreError> {
    let mut segments = Vec::with_capacity(p.segments.len());
    for s in &p.segments {
        let outcome = match &s.value.outcome {
            Outcome::Determined(CellFormula::Num(aff)) => Outcome::Determined(*aff),
            Outcome::Determined(other) => {
                return Err(CoreError::TypeMismatch(format!(
                    "expected numeric formula, got {}",
                    other
                )))
            }
            Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
        };
        segments.push(Segment {
            interval: s.interval,
            value: CellVal::with_provenance(
                outcome,
                s.value.branches.clone(),
                s.value.citations.clone(),
            ),
        });
    }
    Ok(Pwa {
        lo: p.lo,
        hi: p.hi,
        segments,
    })
}

pub fn pwa_add(a: &PwaNum, b: &PwaNum) -> Result<PwaNum, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
            x.checked_add(y)
        })?;
        Ok(vec![Segment {
            interval: atom,
            value: CellVal::with_provenance(outcome, branches, citations),
        }])
    })
}

pub fn pwa_sub(a: &PwaNum, b: &PwaNum) -> Result<PwaNum, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
            x.checked_sub(y)
        })?;
        Ok(vec![Segment {
            interval: atom,
            value: CellVal::with_provenance(outcome, branches, citations),
        }])
    })
}

pub fn pwa_scale(factor: Rational, a: &PwaNum) -> Result<PwaNum, CoreError> {
    let mut segments = Vec::with_capacity(a.segments.len());
    for seg in &a.segments {
        let outcome = seg
            .value
            .outcome
            .clone()
            .try_map(|aff| aff.checked_scale(factor))?;
        segments.push(Segment {
            interval: seg.interval,
            value: CellVal::with_provenance(
                outcome,
                seg.value.branches.clone(),
                seg.value.citations.clone(),
            ),
        });
    }
    Ok(Pwa {
        lo: a.lo,
        hi: a.hi,
        segments,
    }
    .coalesce())
}

pub fn pwa_mul(a: &PwaNum, b: &PwaNum) -> Result<PwaNum, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
            x.checked_mul_affine(y)
        })?;
        Ok(vec![Segment {
            interval: atom,
            value: CellVal::with_provenance(outcome, branches, citations),
        }])
    })
}

pub fn pwa_minmax(a: &PwaNum, b: &PwaNum, is_min: bool) -> Result<PwaNum, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        match (&va.outcome, &vb.outcome) {
            (Outcome::Determined(fa), Outcome::Determined(fb)) => {
                if atom.is_point() {
                    let xa = fa.eval(atom.lo)?;
                    let xb = fb.eval(atom.lo)?;
                    let pick_a = if xa != xb {
                        if is_min {
                            xa < xb
                        } else {
                            xa > xb
                        }
                    } else if atom.lo == a.lo {
                        if is_min {
                            fa.slope <= fb.slope
                        } else {
                            fa.slope >= fb.slope
                        }
                    } else if is_min {
                        fa.slope >= fb.slope
                    } else {
                        fa.slope <= fb.slope
                    };
                    let chosen = if pick_a { *fa } else { *fb };
                    return Ok(vec![Segment {
                        interval: atom,
                        value: CellVal::with_provenance(
                            Outcome::Determined(chosen),
                            branches,
                            citations,
                        ),
                    }]);
                }
                let diff = fa.checked_sub(*fb)?;
                if !diff.slope.is_zero() {
                    let root = diff.intercept.checked_neg()?.checked_div(diff.slope)?;
                    if root > atom.lo && root < atom.hi {
                        let left_int = Interval::open(atom.lo, root);
                        let mid_pt = Interval::point(root);
                        let right_int = Interval::open(root, atom.hi);
                        let lmid = left_int.midpoint()?;
                        let rmid = right_int.midpoint()?;
                        let left_a = if is_min {
                            fa.eval(lmid)? <= fb.eval(lmid)?
                        } else {
                            fa.eval(lmid)? >= fb.eval(lmid)?
                        };
                        let right_a = if is_min {
                            fa.eval(rmid)? <= fb.eval(rmid)?
                        } else {
                            fa.eval(rmid)? >= fb.eval(rmid)?
                        };
                        let left_f = if left_a { *fa } else { *fb };
                        let right_f = if right_a { *fa } else { *fb };
                        return Ok(vec![
                            Segment {
                                interval: left_int,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(left_f),
                                    branches.clone(),
                                    citations.clone(),
                                ),
                            },
                            Segment {
                                interval: mid_pt,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(left_f),
                                    branches.clone(),
                                    citations.clone(),
                                ),
                            },
                            Segment {
                                interval: right_int,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(right_f),
                                    branches,
                                    citations,
                                ),
                            },
                        ]);
                    }
                }
                let mid = atom.midpoint()?;
                let pick_a = if is_min {
                    fa.eval(mid)? <= fb.eval(mid)?
                } else {
                    fa.eval(mid)? >= fb.eval(mid)?
                };
                let chosen = if pick_a { *fa } else { *fb };
                Ok(vec![Segment {
                    interval: atom,
                    value: CellVal::with_provenance(
                        Outcome::Determined(chosen),
                        branches,
                        citations,
                    ),
                }])
            }
            _ => {
                let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, _| {
                    Ok::<Affine, CoreError>(x)
                })?;
                Ok(vec![Segment {
                    interval: atom,
                    value: CellVal::with_provenance(outcome, branches, citations),
                }])
            }
        }
    })
}

fn eval_cmp_zero(val: Rational, op: CmpOp) -> bool {
    match op {
        CmpOp::Lt => val < Rational::ZERO,
        CmpOp::Le => val <= Rational::ZERO,
        CmpOp::Eq => val == Rational::ZERO,
        CmpOp::Ge => val >= Rational::ZERO,
        CmpOp::Gt => val > Rational::ZERO,
    }
}

pub fn pwa_cmp(lhs: &PwaNum, op: CmpOp, rhs: &PwaNum) -> Result<PwaBool, CoreError> {
    combine_pwa(lhs, rhs, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        match (&va.outcome, &vb.outcome) {
            (Outcome::Determined(fa), Outcome::Determined(fb)) => {
                let diff = fa.checked_sub(*fb)?;
                if atom.is_point() {
                    let d = diff.eval(atom.lo)?;
                    return Ok(vec![Segment {
                        interval: atom,
                        value: CellVal::with_provenance(
                            Outcome::Determined(eval_cmp_zero(d, op)),
                            branches,
                            citations,
                        ),
                    }]);
                }
                if !diff.slope.is_zero() {
                    let root = diff.intercept.checked_neg()?.checked_div(diff.slope)?;
                    if root > atom.lo && root < atom.hi {
                        let left_int = Interval::open(atom.lo, root);
                        let mid_pt = Interval::point(root);
                        let right_int = Interval::open(root, atom.hi);
                        let lval = eval_cmp_zero(diff.eval(left_int.midpoint()?)?, op);
                        let mval = eval_cmp_zero(Rational::ZERO, op);
                        let rval = eval_cmp_zero(diff.eval(right_int.midpoint()?)?, op);
                        return Ok(vec![
                            Segment {
                                interval: left_int,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(lval),
                                    branches.clone(),
                                    citations.clone(),
                                ),
                            },
                            Segment {
                                interval: mid_pt,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(mval),
                                    branches.clone(),
                                    citations.clone(),
                                ),
                            },
                            Segment {
                                interval: right_int,
                                value: CellVal::with_provenance(
                                    Outcome::Determined(rval),
                                    branches,
                                    citations,
                                ),
                            },
                        ]);
                    }
                }
                let mid = atom.midpoint()?;
                let val = eval_cmp_zero(diff.eval(mid)?, op);
                Ok(vec![Segment {
                    interval: atom,
                    value: CellVal::with_provenance(Outcome::Determined(val), branches, citations),
                }])
            }
            _ => {
                let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |_, _| {
                    Ok::<bool, CoreError>(false)
                })?;
                Ok(vec![Segment {
                    interval: atom,
                    value: CellVal::with_provenance(outcome, branches, citations),
                }])
            }
        }
    })
}

pub fn pwa_sym_pred<F>(expr: &PwaVal, mut pred: F) -> Result<PwaBool, CoreError>
where
    F: FnMut(&str) -> bool,
{
    let mut segments = Vec::with_capacity(expr.segments.len());
    for s in &expr.segments {
        let outcome = match &s.value.outcome {
            Outcome::Determined(CellFormula::Sym(sym)) => Outcome::Determined(pred(sym)),
            Outcome::Determined(other) => {
                return Err(CoreError::TypeMismatch(format!(
                    "expected sym formula, got {}",
                    other
                )))
            }
            Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
        };
        segments.push(Segment {
            interval: s.interval,
            value: CellVal::with_provenance(
                outcome,
                s.value.branches.clone(),
                s.value.citations.clone(),
            ),
        });
    }
    Ok(Pwa {
        lo: expr.lo,
        hi: expr.hi,
        segments,
    }
    .coalesce())
}

pub fn pwa_has_tag(expr: &PwaVal, tag: &str) -> Result<PwaBool, CoreError> {
    let mut segments = Vec::with_capacity(expr.segments.len());
    for s in &expr.segments {
        let outcome = match &s.value.outcome {
            Outcome::Determined(CellFormula::Set(set)) => Outcome::Determined(set.contains(tag)),
            Outcome::Determined(other) => {
                return Err(CoreError::TypeMismatch(format!(
                    "expected set formula for has_tag, got {}",
                    other
                )))
            }
            Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
        };
        segments.push(Segment {
            interval: s.interval,
            value: CellVal::with_provenance(
                outcome,
                s.value.branches.clone(),
                s.value.citations.clone(),
            ),
        });
    }
    Ok(Pwa {
        lo: expr.lo,
        hi: expr.hi,
        segments,
    }
    .coalesce())
}

pub fn pwa_set_union(a: &PwaVal, b: &PwaVal) -> Result<PwaVal, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
            match (x, y) {
                (CellFormula::Set(mut sa), CellFormula::Set(sb)) => {
                    sa.extend(sb);
                    Ok(CellFormula::Set(sa))
                }
                (lx, ly) => Err(CoreError::TypeMismatch(format!(
                    "set_union expects set operands, got {} and {}",
                    lx, ly
                ))),
            }
        })?;
        Ok(vec![Segment {
            interval: atom,
            value: CellVal::with_provenance(outcome, branches, citations),
        }])
    })
}

pub fn pwa_set_diff(a: &PwaVal, b: &PwaVal) -> Result<PwaVal, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        let (branches, citations) = merge_meta(va, vb);
        let outcome = Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
            match (x, y) {
                (CellFormula::Set(sa), CellFormula::Set(sb)) => {
                    let diff: BTreeSet<String> = sa.difference(&sb).cloned().collect();
                    Ok(CellFormula::Set(diff))
                }
                (lx, ly) => Err(CoreError::TypeMismatch(format!(
                    "set_diff expects set operands, got {} and {}",
                    lx, ly
                ))),
            }
        })?;
        Ok(vec![Segment {
            interval: atom,
            value: CellVal::with_provenance(outcome, branches, citations),
        }])
    })
}

pub fn pwa_tag_if(cond: &PwaBool, label: Option<&str>, tag: &str) -> PwaVal {
    let segments = cond
        .segments
        .iter()
        .map(|s| {
            let mut branches = s.value.branches.clone();
            let outcome = match &s.value.outcome {
                Outcome::Determined(true) => {
                    if let Some(lbl) = label {
                        branches.insert(format!("{}:on", lbl));
                    }
                    let mut set = BTreeSet::new();
                    set.insert(tag.to_string());
                    Outcome::Determined(CellFormula::Set(set))
                }
                Outcome::Determined(false) => {
                    if let Some(lbl) = label {
                        branches.insert(format!("{}:off", lbl));
                    }
                    Outcome::Determined(CellFormula::Set(BTreeSet::new()))
                }
                Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
                Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
            };
            Segment {
                interval: s.interval,
                value: CellVal::with_provenance(outcome, branches, s.value.citations.clone()),
            }
        })
        .collect();
    Pwa {
        lo: cond.lo,
        hi: cond.hi,
        segments,
    }
    .coalesce()
}

/// One step of a left-to-right `and` (`continue_on = true`) or `or` (`continue_on = false`).
///
/// Where the operands so far are `Determined(continue_on)` the next operand decides, and its
/// provenance is added. Everywhere else the result so far stands and the next operand is not
/// consulted: an operand that is unresolved or out of scope cannot override an earlier operand
/// that already decided the result, and it cannot be reached past one that left it undetermined.
/// This is what the direct point evaluator does, so both give the same answer at every point
/// whatever window is swept.
pub(crate) fn short_circuit_step(
    so_far: &CellVal<bool>,
    next: &CellVal<bool>,
    continue_on: bool,
) -> CellVal<bool> {
    if matches!(so_far.outcome, Outcome::Determined(v) if v == continue_on) {
        let (branches, citations) = merge_meta(so_far, next);
        CellVal::with_provenance(next.outcome.clone(), branches, citations)
    } else {
        so_far.clone()
    }
}

/// Left-to-right conjunction of `a` then `b`; see [`short_circuit_step`].
pub fn pwa_bool_and(a: &PwaBool, b: &PwaBool) -> Result<PwaBool, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        Ok(vec![Segment {
            interval: atom,
            value: short_circuit_step(va, vb, true),
        }])
    })
}

/// Left-to-right disjunction of `a` then `b`; see [`short_circuit_step`].
pub fn pwa_bool_or(a: &PwaBool, b: &PwaBool) -> Result<PwaBool, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        Ok(vec![Segment {
            interval: atom,
            value: short_circuit_step(va, vb, false),
        }])
    })
}

pub fn pwa_bool_not(a: &PwaBool) -> PwaBool {
    let segments = a
        .segments
        .iter()
        .map(|s| Segment {
            interval: s.interval,
            value: CellVal::with_provenance(
                s.value.outcome.clone().map(|b| !b),
                s.value.branches.clone(),
                s.value.citations.clone(),
            ),
        })
        .collect();
    Pwa {
        lo: a.lo,
        hi: a.hi,
        segments,
    }
    .coalesce()
}

pub fn pwa_when_val(
    cond: &PwaBool,
    then_tag: Option<String>,
    else_tag: Option<String>,
    then_pwa: Option<&PwaVal>,
    else_pwa: Option<&PwaVal>,
) -> Result<PwaVal, CoreError> {
    let mut pts = BTreeSet::new();
    pts.insert(cond.lo);
    pts.insert(cond.hi);
    for s in &cond.segments {
        pts.insert(s.interval.lo);
        pts.insert(s.interval.hi);
    }
    if let Some(tp) = then_pwa {
        for s in &tp.segments {
            pts.insert(s.interval.lo);
            pts.insert(s.interval.hi);
        }
    }
    if let Some(ep) = else_pwa {
        for s in &ep.segments {
            pts.insert(s.interval.lo);
            pts.insert(s.interval.hi);
        }
    }
    let atoms = build_atoms(pts, cond.lo, cond.hi);
    let mut segments = Vec::with_capacity(atoms.len());
    for atom in atoms {
        let vc = cond.lookup_atom(atom)?;
        let cell = match &vc.outcome {
            Outcome::Determined(true) => {
                let vt = then_pwa
                    .ok_or_else(|| CoreError::Internal("missing then branch".to_string()))?
                    .lookup_atom(atom)?;
                let mut branches = vc.branches.clone();
                branches.extend(vt.branches.iter().cloned());
                if let Some(t) = &then_tag {
                    branches.insert(t.clone());
                }
                let mut citations = vc.citations.clone();
                citations.extend(vt.citations.iter().cloned());
                CellVal::with_provenance(vt.outcome.clone(), branches, citations)
            }
            Outcome::Determined(false) => {
                let ve = else_pwa
                    .ok_or_else(|| CoreError::Internal("missing else branch".to_string()))?
                    .lookup_atom(atom)?;
                let mut branches = vc.branches.clone();
                branches.extend(ve.branches.iter().cloned());
                if let Some(t) = &else_tag {
                    branches.insert(t.clone());
                }
                let mut citations = vc.citations.clone();
                citations.extend(ve.citations.iter().cloned());
                CellVal::with_provenance(ve.outcome.clone(), branches, citations)
            }
            Outcome::Unresolved(m) => CellVal::with_provenance(
                Outcome::Unresolved(m.clone()),
                vc.branches.clone(),
                vc.citations.clone(),
            ),
            Outcome::OutsideScope(b) => CellVal::with_provenance(
                Outcome::OutsideScope(b.clone()),
                vc.branches.clone(),
                vc.citations.clone(),
            ),
        };
        segments.push(Segment {
            interval: atom,
            value: cell,
        });
    }
    Ok(Pwa {
        lo: cond.lo,
        hi: cond.hi,
        segments,
    }
    .coalesce())
}

pub fn pwa_brackets(
    label: Option<&str>,
    input: &PwaNum,
    tiers: &[(Option<Rational>, Rational, Option<String>)],
) -> Result<PwaNum, CoreError> {
    let mut tier_starts: Vec<(Rational, Option<Rational>, Rational, Rational, String)> = Vec::new();
    let mut prev_cap = Rational::ZERO;
    let mut accum_tax = Rational::ZERO;
    for (idx, (up_to, rate, tlabel)) in tiers.iter().enumerate() {
        let name = tlabel
            .clone()
            .unwrap_or_else(|| format!("tier_{}", idx + 1));
        tier_starts.push((prev_cap, *up_to, *rate, accum_tax, name));
        if let Some(cap) = up_to {
            let width = cap.checked_sub(prev_cap)?;
            accum_tax = accum_tax.checked_add(width.checked_mul(*rate)?)?;
            prev_cap = *cap;
        }
    }

    let mut thresholds = vec![Rational::ZERO];
    for (up_to, _, _) in tiers {
        if let Some(cap) = up_to {
            thresholds.push(*cap);
        }
    }

    let mut out_segments = Vec::new();
    for seg in &input.segments {
        match &seg.value.outcome {
            Outcome::Determined(aff) => {
                let mut split_pts = BTreeSet::new();
                split_pts.insert(seg.interval.lo);
                split_pts.insert(seg.interval.hi);
                if !aff.slope.is_zero() {
                    for t in &thresholds {
                        let root = t.checked_sub(aff.intercept)?.checked_div(aff.slope)?;
                        if root > seg.interval.lo && root < seg.interval.hi {
                            split_pts.insert(root);
                        }
                    }
                }
                let atoms = build_atoms(split_pts, seg.interval.lo, seg.interval.hi);
                for atom in atoms {
                    if atom.is_point() && !seg.interval.contains(atom.lo) {
                        continue;
                    }
                    let probe = if atom.is_point() {
                        atom.lo
                    } else {
                        atom.midpoint()?
                    };
                    let u_val = aff.eval(probe)?;
                    let mut branches = seg.value.branches.clone();
                    let citations = seg.value.citations.clone();
                    let is_zero_tier = if atom.is_point() {
                        u_val < Rational::ZERO || (u_val.is_zero() && aff.slope.is_zero())
                    } else {
                        u_val <= Rational::ZERO
                    };
                    let result_aff = if is_zero_tier {
                        if let Some(lbl) = label {
                            branches.insert(format!("{}:zero", lbl));
                        }
                        Affine::constant(Rational::ZERO)
                    } else {
                        let mut matched = None;
                        for (idx, (t_lo, t_hi, rate, base_tax, tname)) in
                            tier_starts.iter().enumerate()
                        {
                            let in_tier = if idx == 0 && u_val.is_zero() {
                                true
                            } else {
                                match t_hi {
                                    Some(cap) => u_val > *t_lo && u_val <= *cap,
                                    None => u_val > *t_lo,
                                }
                            };
                            if in_tier {
                                matched = Some((*t_lo, *rate, *base_tax, tname.clone()));
                                break;
                            }
                        }
                        if let Some((t_lo, rate, base_tax, tname)) = matched {
                            if let Some(lbl) = label {
                                branches.insert(format!("{}:{}", lbl, tname));
                            }
                            let excess = aff.checked_sub(Affine::constant(t_lo))?;
                            let marg = excess.checked_scale(rate)?;
                            marg.checked_add(Affine::constant(base_tax))?
                        } else {
                            if let Some(lbl) = label {
                                branches.insert(format!("{}:capped", lbl));
                            }
                            Affine::constant(accum_tax)
                        }
                    };
                    out_segments.push(Segment {
                        interval: atom,
                        value: CellVal::with_provenance(
                            Outcome::Determined(result_aff),
                            branches,
                            citations,
                        ),
                    });
                }
            }
            other => {
                out_segments.push(Segment {
                    interval: seg.interval,
                    value: CellVal::with_provenance(
                        other.clone(),
                        seg.value.branches.clone(),
                        seg.value.citations.clone(),
                    ),
                });
            }
        }
    }

    Ok(Pwa {
        lo: input.lo,
        hi: input.hi,
        segments: out_segments,
    }
    .coalesce())
}

pub fn pwa_linear_phaseout(
    label: Option<&str>,
    base: &PwaNum,
    metric: &PwaNum,
    start: Rational,
    end: Rational,
) -> Result<PwaNum, CoreError> {
    let width = end.checked_sub(start)?;
    combine_pwa(base, metric, |atom, vb, vm| {
        let (base_branches, citations) = merge_meta(vb, vm);
        match (&vb.outcome, &vm.outcome) {
            (Outcome::Determined(f_base), Outcome::Determined(f_metric)) => {
                let mut split_pts = BTreeSet::new();
                split_pts.insert(atom.lo);
                split_pts.insert(atom.hi);
                if !atom.is_point() && !f_metric.slope.is_zero() {
                    for t in [start, end] {
                        let root = t
                            .checked_sub(f_metric.intercept)?
                            .checked_div(f_metric.slope)?;
                        if root > atom.lo && root < atom.hi {
                            split_pts.insert(root);
                        }
                    }
                }
                let sub_atoms = if atom.is_point() {
                    vec![atom]
                } else {
                    build_atoms(split_pts, atom.lo, atom.hi)
                        .into_iter()
                        .filter(|sa| !(sa.is_point() && (sa.lo == atom.lo || sa.lo == atom.hi)))
                        .collect()
                };
                let mut segs = Vec::with_capacity(sub_atoms.len());
                for sa in sub_atoms {
                    let probe = if sa.is_point() { sa.lo } else { sa.midpoint()? };
                    let mval = f_metric.eval(probe)?;
                    let mut branches = base_branches.clone();
                    let aff = if mval <= start {
                        if let Some(lbl) = label {
                            branches.insert(format!("{}:full", lbl));
                        }
                        *f_base
                    } else if mval >= end {
                        if let Some(lbl) = label {
                            branches.insert(format!("{}:exhausted", lbl));
                        }
                        Affine::constant(Rational::ZERO)
                    } else {
                        if let Some(lbl) = label {
                            branches.insert(format!("{}:phaseout", lbl));
                        }
                        let rem = Affine::constant(end).checked_sub(*f_metric)?;
                        let frac = rem.checked_scale(Rational::ONE.checked_div(width)?)?;
                        f_base.checked_mul_affine(frac)?
                    };
                    segs.push(Segment {
                        interval: sa,
                        value: CellVal::with_provenance(
                            Outcome::Determined(aff),
                            branches,
                            citations.clone(),
                        ),
                    });
                }
                Ok(segs)
            }
            _ => {
                let outcome = Outcome::combine(vb.outcome.clone(), vm.outcome.clone(), |x, _| {
                    Ok::<Affine, CoreError>(x)
                })?;
                Ok(vec![Segment {
                    interval: atom,
                    value: CellVal::with_provenance(outcome, base_branches, citations),
                }])
            }
        }
    })
}

pub fn refine_outputs(
    lo: Rational,
    hi: Rational,
    outputs: &BTreeMap<String, PwaVal>,
) -> Result<Vec<(Interval, BTreeMap<String, CellVal<CellFormula>>)>, CoreError> {
    let mut pts = BTreeSet::new();
    pts.insert(lo);
    pts.insert(hi);
    for pwa in outputs.values() {
        for seg in &pwa.segments {
            pts.insert(seg.interval.lo);
            pts.insert(seg.interval.hi);
        }
    }
    let atoms = build_atoms(pts, lo, hi);
    let mut raw: Vec<(Interval, BTreeMap<String, CellVal<CellFormula>>)> =
        Vec::with_capacity(atoms.len());
    for atom in atoms {
        let mut cell_map = BTreeMap::new();
        for (name, pwa) in outputs {
            cell_map.insert(name.clone(), pwa.lookup_atom(atom)?.clone());
        }
        raw.push((atom, cell_map));
    }
    let mut merged: Vec<(Interval, BTreeMap<String, CellVal<CellFormula>>)> = Vec::new();
    for (intv, map) in raw {
        if let Some((prev_intv, prev_map)) = merged.last_mut() {
            if *prev_map == map && prev_intv.hi == intv.lo && (prev_intv.hi_inc || intv.lo_inc) {
                prev_intv.hi = intv.hi;
                prev_intv.hi_inc = intv.hi_inc;
                continue;
            }
        }
        merged.push((intv, map));
    }
    Ok(merged)
}
