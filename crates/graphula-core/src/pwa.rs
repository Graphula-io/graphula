use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use graphula_ir::{CmpOp, Outcome, Rational, RationalError, WideRational};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    Rational(RationalError),
    NonAffineSweep(String),
    InvalidRange(String),
    InvalidInput(String),
    TypeMismatch(String),
    CellLimitExceeded(usize),
    SegmentLimitExceeded(usize),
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
            CoreError::SegmentLimitExceeded(max) => {
                write!(f, "1D sweep exceeded maximum segment limit ({})", max)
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
        let lo_w = WideRational::from_rational(self.lo);
        let hi_w = WideRational::from_rational(self.hi);
        let sum = lo_w.add(&hi_w);
        sum.checked_div(Rational::from_int(2))?
            .to_rational()
            .ok_or(CoreError::Rational(RationalError::Overflow))
    }

    /// Picks a human-friendly low-denominator exact rational strictly inside the middle half
    /// `(lo + w/4, hi - w/4)` (or the centered midpoint whenever its denominator is already at
    /// least as small), falling back to the full open interval `(lo, hi)` if needed.
    pub fn simple_witness(&self) -> Result<Rational, CoreError> {
        if self.lo == self.hi {
            return Ok(self.lo);
        }
        let lo_w = WideRational::from_rational(self.lo);
        let hi_w = WideRational::from_rational(self.hi);
        let two = Rational::from_int(2);
        let four = Rational::from_int(4);
        let w = hi_w.sub(&lo_w);
        let mid_w = lo_w.add(&hi_w).checked_div(two)?;
        let q = w.checked_div(four)?;
        let q_lo = lo_w.add(&q);
        let q_hi = hi_w.sub(&q);
        let mid_r = mid_w.to_rational();
        let cand_r =
            WideRational::simplest_in_open_interval(&q_lo, &q_hi).and_then(|c| c.to_rational());
        match (mid_r, cand_r) {
            (Some(m), Some(s)) => Ok(if m.den() <= s.den() { m } else { s }),
            (None, Some(s)) => Ok(s),
            (m_opt, None) => {
                if let Some(s_full) = WideRational::simplest_in_open_interval(&lo_w, &hi_w)
                    .and_then(|c| c.to_rational())
                {
                    Ok(s_full)
                } else if let Some(m) = m_opt {
                    Ok(m)
                } else {
                    Err(CoreError::Rational(RationalError::Overflow))
                }
            }
        }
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
        let mut cursor = if atom.is_point() {
            self.segments.partition_point(|s| {
                s.interval.hi < atom.lo || (s.interval.hi == atom.lo && !s.interval.hi_inc)
            })
        } else {
            self.segments.partition_point(|s| s.interval.hi <= atom.lo)
        };
        self.lookup_atom_from(atom, &mut cursor)
    }

    /// Looks up `atom` advancing `cursor` monotonically across sorted disjoint segments.
    /// Callers must query atoms in strictly ascending order across `[self.lo, self.hi]`.
    pub(crate) fn lookup_atom_from(
        &self,
        atom: Interval,
        cursor: &mut usize,
    ) -> Result<&T, CoreError> {
        if atom.is_point() {
            while *cursor < self.segments.len() {
                let iv = self.segments[*cursor].interval;
                if iv.hi < atom.lo || (iv.hi == atom.lo && !iv.hi_inc) {
                    *cursor += 1;
                } else {
                    break;
                }
            }
            if let Some(seg) = self.segments.get(*cursor) {
                if seg.interval.contains(atom.lo) {
                    return Ok(&seg.value);
                }
            }
            Err(CoreError::Internal(format!(
                "point {} not covered by partition",
                atom.lo
            )))
        } else {
            while *cursor < self.segments.len() && self.segments[*cursor].interval.hi <= atom.lo {
                *cursor += 1;
            }
            if let Some(seg) = self.segments.get(*cursor) {
                if seg.interval.covers_open(atom.lo, atom.hi) {
                    return Ok(&seg.value);
                }
            }
            Err(CoreError::Internal(format!(
                "interval {} not covered by partition",
                atom
            )))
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

fn build_atoms_from_sorted(pts: &[Rational]) -> Vec<Interval> {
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

fn build_atoms_from_vec(mut pts: Vec<Rational>, lo: Rational, hi: Rational) -> Vec<Interval> {
    pts.retain(|p| *p >= lo && *p <= hi);
    pts.push(lo);
    pts.push(hi);
    pts.sort_unstable();
    pts.dedup();
    build_atoms_from_sorted(&pts)
}

fn push_segment_points<T>(pts: &mut Vec<Rational>, segments: &[Segment<T>]) {
    for s in segments {
        pts.push(s.interval.lo);
        pts.push(s.interval.hi);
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
    build_atoms_from_sorted(&pts)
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

/// Maximum number of piecewise segments a single 1D sweep operation may produce.
/// Fail-closed analogue of the 2D `--max-cells` budget.
pub const MAX_SEGMENTS_1D: usize = 1_000_000;

fn check_segment_limit(len: usize, max: usize) -> Result<(), CoreError> {
    if len > max {
        Err(CoreError::SegmentLimitExceeded(max))
    } else {
        Ok(())
    }
}

pub fn combine_pwa<A, B, C, F>(a: &Pwa<A>, b: &Pwa<B>, f: F) -> Result<Pwa<C>, CoreError>
where
    A: Clone + Eq,
    B: Clone + Eq,
    C: Clone + Eq,
    F: FnMut(Interval, &A, &B) -> Result<Vec<Segment<C>>, CoreError>,
{
    combine_pwa_with_limit(a, b, f, MAX_SEGMENTS_1D)
}

pub(crate) fn combine_pwa_with_limit<A, B, C, F>(
    a: &Pwa<A>,
    b: &Pwa<B>,
    mut f: F,
    max_segments: usize,
) -> Result<Pwa<C>, CoreError>
where
    A: Clone + Eq,
    B: Clone + Eq,
    C: Clone + Eq,
    F: FnMut(Interval, &A, &B) -> Result<Vec<Segment<C>>, CoreError>,
{
    let mut pts = Vec::with_capacity((a.segments.len() + b.segments.len()) * 2 + 2);
    push_segment_points(&mut pts, &a.segments);
    push_segment_points(&mut pts, &b.segments);
    let atoms = build_atoms_from_vec(pts, a.lo, a.hi);
    check_segment_limit(atoms.len(), max_segments)?;
    let mut segments = Vec::with_capacity(atoms.len());
    let mut cur_a = 0usize;
    let mut cur_b = 0usize;
    for atom in atoms {
        let va = a.lookup_atom_from(atom, &mut cur_a)?;
        let vb = b.lookup_atom_from(atom, &mut cur_b)?;
        segments.extend(f(atom, va, vb)?);
        check_segment_limit(segments.len(), max_segments)?;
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

/// One step of an `and` (`settles` is `false`) or of an `or` (`settles` is `true`) over two
/// operands. It gives the same result whichever operand comes first, and folding it over any
/// number of operands gives the same result in any order and any grouping.
///
/// The outcome is that of [`settle_outcome`]. What the result cites depends on whether an
/// operand settled it:
///
/// - Where an operand settles the condition, the other operands change nothing, and the result
///   carries the active branches and citations of one settling operand and of no other. Of two
///   that settle it is the one [`reads_less`] prefers, so that a condition settled by a fact that
///   cites nothing cites nothing, whatever else it was written with.
/// - Where no operand settles, every operand was needed to reach the outcome, and the result
///   carries the active branches and citations of both.
pub(crate) fn settle_step(a: &CellVal<bool>, b: &CellVal<bool>, settles: bool) -> CellVal<bool> {
    let settled = Outcome::Determined(settles);
    match (a.outcome == settled, b.outcome == settled) {
        (true, true) => {
            if reads_less(b, a) {
                b.clone()
            } else {
                a.clone()
            }
        }
        (true, false) => a.clone(),
        (false, true) => b.clone(),
        (false, false) => {
            let (branches, citations) = merge_meta(a, b);
            CellVal::with_provenance(
                settle_outcome(&a.outcome, &b.outcome, settles),
                branches,
                citations,
            )
        }
    }
}

/// [`settle_step`] for a caller that owns both operands: the same result, with the operand that
/// is kept moved and no operand copied. Where neither operand settles, the branches and
/// citations of the second are moved into the sets of the first, and the text of an outcome
/// that is not determined is still copied. The point evaluator folds a condition with it.
pub(crate) fn settle_owned(a: CellVal<bool>, b: CellVal<bool>, settles: bool) -> CellVal<bool> {
    let settled = Outcome::Determined(settles);
    match (a.outcome == settled, b.outcome == settled) {
        (true, true) => {
            if reads_less(&b, &a) {
                b
            } else {
                a
            }
        }
        (true, false) => a,
        (false, true) => b,
        (false, false) => {
            let outcome = settle_outcome(&a.outcome, &b.outcome, settles);
            let (mut branches, mut citations) = (a.branches, a.citations);
            branches.extend(b.branches);
            citations.extend(b.citations);
            CellVal::with_provenance(outcome, branches, citations)
        }
    }
}

/// Whether `a` is preferred to `b` as the operand that explains a settled condition: the one
/// with fewer active branches and citations taken together, and of two with as many the one
/// whose active branches sort first, then the one whose citations do. The order looks at what
/// the operands cite and never at where they were written.
fn reads_less(a: &CellVal<bool>, b: &CellVal<bool>) -> bool {
    let key = |v: &CellVal<bool>| v.branches.len() + v.citations.len();
    (key(a), &a.branches, &a.citations) < (key(b), &b.branches, &b.citations)
}

/// Whether a value settles an `and` (`settles` is `false`) or an `or` (`settles` is `true`) and
/// cites nothing. No other operand can then change the outcome of the condition or what it
/// cites: the outcome is settled, and nothing reads less than nothing.
pub(crate) fn prunes(v: &CellVal<bool>, settles: bool) -> bool {
    v.outcome == Outcome::Determined(settles) && v.branches.is_empty() && v.citations.is_empty()
}

/// The refusal to report when several operands of one condition were refused: the same one in
/// whatever order the operands were written.
pub(crate) fn first_refusal(mut refusals: Vec<CoreError>) -> Option<CoreError> {
    let rank = |e: &CoreError| match e {
        CoreError::NonAffineSweep(_) => 0,
        CoreError::CellLimitExceeded(_) => 1,
        _ => 2,
    };
    refusals.sort_by_key(|e| (rank(e), e.to_string()));
    refusals.into_iter().next()
}

/// Whether an error is a refusal: the engine declining an input it cannot answer exactly. An
/// operand that was refused is set aside until it is known whether another operand prunes it.
pub(crate) fn is_refusal(e: &CoreError) -> bool {
    matches!(
        e,
        CoreError::Rational(_) | CoreError::NonAffineSweep(_) | CoreError::CellLimitExceeded(_)
    )
}

/// The outcome of an `and` (`settles` is `false`) or of an `or` (`settles` is `true`) of two
/// operands.
///
/// An operand that is determined and equal to `settles` settles the outcome whatever the other
/// operand is: an `and` with a `false` operand is `false`, and an `or` with a `true` operand is
/// `true`. Otherwise the outcome that is not determined is reported, `outside_scope` before
/// `unresolved`, and of two of one kind the one whose text sorts first. With both operands
/// determined and neither settling, the outcome is the other value.
pub(crate) fn settle_outcome(a: &Outcome<bool>, b: &Outcome<bool>, settles: bool) -> Outcome<bool> {
    let settled = Outcome::Determined(settles);
    if *a == settled || *b == settled {
        return settled;
    }
    match (a, b) {
        (Outcome::OutsideScope(m), Outcome::OutsideScope(n)) => {
            Outcome::OutsideScope(m.min(n).clone())
        }
        (Outcome::OutsideScope(m), _) | (_, Outcome::OutsideScope(m)) => {
            Outcome::OutsideScope(m.clone())
        }
        (Outcome::Unresolved(m), Outcome::Unresolved(n)) => Outcome::Unresolved(m.min(n).clone()),
        (Outcome::Unresolved(m), _) | (_, Outcome::Unresolved(m)) => Outcome::Unresolved(m.clone()),
        (Outcome::Determined(_), Outcome::Determined(_)) => Outcome::Determined(!settles),
    }
}

/// Conjunction of `a` and `b`, in either order; see [`settle_step`].
pub fn pwa_bool_and(a: &PwaBool, b: &PwaBool) -> Result<PwaBool, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        Ok(vec![Segment {
            interval: atom,
            value: settle_step(va, vb, false),
        }])
    })
}

/// Disjunction of `a` and `b`, in either order; see [`settle_step`].
pub fn pwa_bool_or(a: &PwaBool, b: &PwaBool) -> Result<PwaBool, CoreError> {
    combine_pwa(a, b, |atom, va, vb| {
        Ok(vec![Segment {
            interval: atom,
            value: settle_step(va, vb, true),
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
    let cap = cond.segments.len()
        + then_pwa.map_or(0, |p| p.segments.len())
        + else_pwa.map_or(0, |p| p.segments.len());
    let mut pts = Vec::with_capacity(cap * 2 + 2);
    push_segment_points(&mut pts, &cond.segments);
    if let Some(tp) = then_pwa {
        push_segment_points(&mut pts, &tp.segments);
    }
    if let Some(ep) = else_pwa {
        push_segment_points(&mut pts, &ep.segments);
    }
    let atoms = build_atoms_from_vec(pts, cond.lo, cond.hi);
    check_segment_limit(atoms.len(), MAX_SEGMENTS_1D)?;
    let mut segments = Vec::with_capacity(atoms.len());
    let mut cur_c = 0usize;
    let mut cur_t = 0usize;
    let mut cur_e = 0usize;
    for atom in atoms {
        let vc = cond.lookup_atom_from(atom, &mut cur_c)?;
        let cell = match &vc.outcome {
            Outcome::Determined(true) => {
                let vt = then_pwa
                    .ok_or_else(|| CoreError::Internal("missing then branch".to_string()))?
                    .lookup_atom_from(atom, &mut cur_t)?;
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
                    .lookup_atom_from(atom, &mut cur_e)?;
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
                check_segment_limit(
                    out_segments.len().saturating_add(atoms.len()),
                    MAX_SEGMENTS_1D,
                )?;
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

pub type RefinedOutputs = Vec<(Interval, BTreeMap<String, CellVal<CellFormula>>)>;

pub fn refine_outputs(
    lo: Rational,
    hi: Rational,
    outputs: &BTreeMap<String, PwaVal>,
) -> Result<RefinedOutputs, CoreError> {
    refine_outputs_with_limit(lo, hi, outputs, MAX_SEGMENTS_1D)
}

/// `refine_outputs` with an explicit segment budget. The union of every output's breakpoints
/// can exceed what any single output holds, so the atoms are checked before any are filled.
pub(crate) fn refine_outputs_with_limit(
    lo: Rational,
    hi: Rational,
    outputs: &BTreeMap<String, PwaVal>,
    max_segments: usize,
) -> Result<RefinedOutputs, CoreError> {
    let total_segs: usize = outputs.values().map(|p| p.segments.len()).sum();
    let mut pts = Vec::with_capacity(total_segs * 2 + 2);
    for pwa in outputs.values() {
        push_segment_points(&mut pts, &pwa.segments);
    }
    let atoms = build_atoms_from_vec(pts, lo, hi);
    check_segment_limit(atoms.len(), max_segments)?;
    let mut cursors = vec![0usize; outputs.len()];
    let mut raw: Vec<(Interval, BTreeMap<String, CellVal<CellFormula>>)> =
        Vec::with_capacity(atoms.len());
    for atom in atoms {
        let mut cell_map = BTreeMap::new();
        for ((name, pwa), cursor) in outputs.iter().zip(cursors.iter_mut()) {
            cell_map.insert(name.clone(), pwa.lookup_atom_from(atom, cursor)?.clone());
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

#[cfg(test)]
mod tests {
    use super::*;

    fn t() -> Outcome<bool> {
        Outcome::Determined(true)
    }
    fn f() -> Outcome<bool> {
        Outcome::Determined(false)
    }
    fn unresolved(m: &str) -> Outcome<bool> {
        Outcome::Unresolved(m.to_string())
    }
    fn outside(m: &str) -> Outcome<bool> {
        Outcome::OutsideScope(m.to_string())
    }

    /// Both determined values, and two outcomes of each kind that is not determined.
    fn outcomes() -> Vec<Outcome<bool>> {
        vec![
            t(),
            f(),
            unresolved("m"),
            unresolved("n"),
            outside("p"),
            outside("q"),
        ]
    }

    #[test]
    fn a_false_operand_makes_an_and_false_whatever_the_other_is() {
        for other in outcomes() {
            assert_eq!(settle_outcome(&f(), &other, false), f(), "{:?}", other);
            assert_eq!(settle_outcome(&other, &f(), false), f(), "{:?}", other);
        }
    }

    #[test]
    fn a_true_operand_makes_an_or_true_whatever_the_other_is() {
        for other in outcomes() {
            assert_eq!(settle_outcome(&t(), &other, true), t(), "{:?}", other);
            assert_eq!(settle_outcome(&other, &t(), true), t(), "{:?}", other);
        }
    }

    #[test]
    fn with_no_operand_settling_the_outcome_follows_the_precedence() {
        // `and`, in which `true` settles nothing.
        assert_eq!(settle_outcome(&t(), &t(), false), t());
        assert_eq!(
            settle_outcome(&t(), &unresolved("m"), false),
            unresolved("m")
        );
        assert_eq!(settle_outcome(&t(), &outside("p"), false), outside("p"));
        assert_eq!(
            settle_outcome(&unresolved("m"), &outside("p"), false),
            outside("p")
        );
        // `or`, in which `false` settles nothing.
        assert_eq!(settle_outcome(&f(), &f(), true), f());
        assert_eq!(
            settle_outcome(&f(), &unresolved("m"), true),
            unresolved("m")
        );
        assert_eq!(settle_outcome(&f(), &outside("p"), true), outside("p"));
        assert_eq!(
            settle_outcome(&unresolved("m"), &outside("p"), true),
            outside("p")
        );
    }

    #[test]
    fn of_two_outcomes_of_one_kind_the_text_that_sorts_first_is_reported() {
        for settles in [false, true] {
            assert_eq!(
                settle_outcome(&unresolved("n"), &unresolved("m"), settles),
                unresolved("m")
            );
            assert_eq!(
                settle_outcome(&outside("q"), &outside("p"), settles),
                outside("p")
            );
        }
    }

    #[test]
    fn the_step_gives_the_same_outcome_in_any_order_and_any_grouping() {
        let all = outcomes();
        for settles in [false, true] {
            for a in &all {
                for b in &all {
                    assert_eq!(
                        settle_outcome(a, b, settles),
                        settle_outcome(b, a, settles),
                        "{:?} {:?}",
                        a,
                        b
                    );
                    for c in &all {
                        let left = settle_outcome(&settle_outcome(a, b, settles), c, settles);
                        let right = settle_outcome(a, &settle_outcome(b, c, settles), settles);
                        assert_eq!(left, right, "{:?} {:?} {:?}", a, b, c);
                    }
                }
            }
        }
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn val(outcome: Outcome<bool>, branches: &[&str], citations: &[&str]) -> CellVal<bool> {
        CellVal::with_provenance(outcome, set(branches), set(citations))
    }

    #[test]
    fn of_two_texts_the_one_with_the_lesser_code_point_first_is_reported() {
        // An upper case letter before a lower case one, a digit by its own value and not by the
        // number it starts, and a letter with an accent after every letter without.
        for (first, second) in [("Z", "a"), ("p10", "p9"), ("z", "\u{e9}t\u{e9}")] {
            for settles in [false, true] {
                for (a, b) in [(first, second), (second, first)] {
                    assert_eq!(
                        settle_outcome(&unresolved(a), &unresolved(b), settles),
                        unresolved(first)
                    );
                    assert_eq!(
                        settle_outcome(&outside(a), &outside(b), settles),
                        outside(first)
                    );
                }
            }
        }
    }

    #[test]
    fn an_operand_that_settles_explains_the_condition_alone() {
        // `a` settles the `and`. `b` is not determined and changes nothing, so it is not cited.
        let a = val(f(), &["a:then"], &["cite-a"]);
        let b = val(unresolved("m"), &["b:else"], &["cite-b"]);
        for (x, y) in [(&a, &b), (&b, &a)] {
            assert_eq!(settle_step(x, y, false), a);
        }
        // The same for an operand that is determined and does not settle.
        let c = val(t(), &["c:then"], &["cite-c"]);
        for (x, y) in [(&a, &c), (&c, &a)] {
            assert_eq!(settle_step(x, y, false), a);
        }
    }

    #[test]
    fn of_two_operands_that_settle_the_one_that_reads_less_explains() {
        let nothing = val(f(), &[], &[]);
        let one = val(f(), &["b:x"], &[]);
        let two = val(f(), &["a:x"], &["cite"]);
        let also_one = val(f(), &["a:x"], &[]);
        let one_citation = val(f(), &[], &["cite"]);
        // (preferred, other): fewer branches and citations together, then the lesser branches,
        // then the lesser citations. An operand that cites nothing is preferred to any other.
        for (preferred, other) in [
            (&nothing, &one),
            (&nothing, &two),
            (&one, &two),
            (&also_one, &one),
            (&one_citation, &one),
        ] {
            assert_eq!(settle_step(preferred, other, false), *preferred);
            assert_eq!(settle_step(other, preferred, false), *preferred);
        }
    }

    #[test]
    fn where_no_operand_settles_every_operand_is_cited() {
        let a = val(t(), &["a:then"], &["cite-a"]);
        let b = val(t(), &["b:else"], &["cite-b"]);
        let c = val(unresolved("m"), &["c:then"], &["cite-c"]);
        for (x, y) in [(&a, &b), (&b, &a)] {
            let both = settle_step(x, y, false);
            assert_eq!(both, val(t(), &["a:then", "b:else"], &["cite-a", "cite-b"]));
        }
        for (x, y) in [(&a, &c), (&c, &a)] {
            assert_eq!(
                settle_step(x, y, false),
                val(
                    unresolved("m"),
                    &["a:then", "c:then"],
                    &["cite-a", "cite-c"]
                )
            );
        }
    }

    #[test]
    fn the_step_gives_the_same_value_in_any_order_and_any_grouping() {
        // Every outcome with nothing cited, with one branch, and with another branch and a
        // citation: the whole value, provenance included, must not depend on order or grouping.
        let mut all: Vec<CellVal<bool>> = Vec::new();
        for outcome in outcomes() {
            all.push(val(outcome.clone(), &[], &[]));
            all.push(val(outcome.clone(), &["k:on"], &[]));
            all.push(val(outcome, &["j:off"], &["cite"]));
        }
        for settles in [false, true] {
            for a in &all {
                for b in &all {
                    assert_eq!(
                        settle_step(a, b, settles),
                        settle_step(b, a, settles),
                        "{:?} {:?}",
                        a,
                        b
                    );
                    for c in &all {
                        let left = settle_step(&settle_step(a, b, settles), c, settles);
                        let right = settle_step(a, &settle_step(b, c, settles), settles);
                        assert_eq!(left, right, "{:?} {:?} {:?}", a, b, c);
                    }
                }
            }
        }
    }

    #[test]
    fn only_a_settling_value_that_cites_nothing_prunes() {
        assert!(prunes(&val(f(), &[], &[]), false));
        assert!(prunes(&val(t(), &[], &[]), true));
        // The value that does not settle, a value that cites something, a value not determined.
        assert!(!prunes(&val(t(), &[], &[]), false));
        assert!(!prunes(&val(f(), &["k:on"], &[]), false));
        assert!(!prunes(&val(f(), &[], &["cite"]), false));
        assert!(!prunes(&val(unresolved("m"), &[], &[]), false));
    }

    #[test]
    fn the_refusal_reported_does_not_depend_on_the_order_of_the_operands() {
        let overflow = || CoreError::Rational(graphula_ir::RationalError::Overflow);
        let non_affine = || CoreError::NonAffineSweep("x * x".to_string());
        let budget = || CoreError::CellLimitExceeded(8);
        for refusals in [
            vec![overflow(), non_affine(), budget()],
            vec![budget(), overflow(), non_affine()],
            vec![non_affine(), budget(), overflow()],
        ] {
            assert!(refusals.iter().all(is_refusal));
            assert_eq!(first_refusal(refusals), Some(non_affine()));
        }
        assert_eq!(first_refusal(Vec::new()), None);
        // An error that is not a refusal is never set aside.
        assert!(!is_refusal(&CoreError::Internal("broken".to_string())));
        assert!(!is_refusal(&CoreError::InvalidInput("bad".to_string())));
    }
    #[test]
    fn settling_two_owned_operands_gives_what_settling_two_borrowed_ones_gives() {
        let set =
            |items: &[&str]| -> BTreeSet<String> { items.iter().map(|s| s.to_string()).collect() };
        let outcomes = [
            Outcome::Determined(true),
            Outcome::Determined(false),
            Outcome::Unresolved("a".to_string()),
            Outcome::Unresolved("b".to_string()),
            Outcome::OutsideScope("a".to_string()),
            Outcome::OutsideScope("b".to_string()),
        ];
        let provenance = [
            (set(&[]), set(&[])),
            (set(&["x"]), set(&[])),
            (set(&["y"]), set(&[])),
            (set(&[]), set(&["c"])),
            (set(&["x", "y"]), set(&["c"])),
        ];
        let mut values = Vec::new();
        for outcome in &outcomes {
            for (branches, citations) in &provenance {
                values.push(CellVal::with_provenance(
                    outcome.clone(),
                    branches.clone(),
                    citations.clone(),
                ));
            }
        }
        let mut compared = 0;
        for settles in [false, true] {
            for a in &values {
                for b in &values {
                    assert_eq!(
                        settle_owned(a.clone(), b.clone(), settles),
                        settle_step(a, b, settles),
                        "{:?} with {:?}, settles = {}",
                        a,
                        b,
                        settles
                    );
                    compared += 1;
                }
            }
        }
        assert_eq!(compared, 1800);
    }

    /// Partition of `[0, k]` into `2k + 1` distinct-valued atoms (points and open spans).
    fn staircase(k: i64) -> Pwa<i64> {
        let mut segments = Vec::new();
        for i in 0..k {
            segments.push(Segment {
                interval: Interval::point(Rational::from_int(i as i128)),
                value: i,
            });
            segments.push(Segment {
                interval: Interval::open(
                    Rational::from_int(i as i128),
                    Rational::from_int(i as i128 + 1),
                ),
                value: i,
            });
        }
        segments.push(Segment {
            interval: Interval::point(Rational::from_int(k as i128)),
            value: k,
        });
        Pwa {
            lo: Rational::from_int(0),
            hi: Rational::from_int(k as i128),
            segments,
        }
    }

    #[test]
    fn combine_pwa_fails_closed_when_segment_limit_exceeded() {
        let k: i64 = 20;
        let a =
            Pwa::constant_over(Rational::from_int(0), Rational::from_int(k as i128), 0i64).unwrap();
        let b = staircase(k);
        let sum = |atom: Interval, x: &i64, y: &i64| {
            Ok(vec![Segment {
                interval: atom,
                value: x + y,
            }])
        };
        let err = combine_pwa_with_limit(&a, &b, sum, 10).unwrap_err();
        assert_eq!(err, CoreError::SegmentLimitExceeded(10));
        let ok = combine_pwa_with_limit(&a, &b, sum, 41).unwrap();
        assert!(!ok.segments.is_empty());
        let err = combine_pwa_with_limit(&a, &b, sum, 40).unwrap_err();
        assert_eq!(err, CoreError::SegmentLimitExceeded(40));
        // Public entry point uses the generous default and still succeeds.
        assert!(combine_pwa(&a, &b, sum).is_ok());
    }

    /// A symbolic output over `[lo, hi]` with a distinct value on every atom of `points`.
    fn sym_over(points: BTreeSet<Rational>, lo: Rational, hi: Rational) -> PwaVal {
        let segments = build_atoms(points, lo, hi)
            .into_iter()
            .enumerate()
            .map(|(i, atom)| Segment {
                interval: atom,
                value: CellVal::new(Outcome::Determined(CellFormula::Sym(i.to_string()))),
            })
            .collect();
        Pwa { lo, hi, segments }
    }

    #[test]
    fn refine_outputs_fails_closed_when_union_of_breakpoints_exceeds_limit() {
        // Output a breaks at every integer in [0, 10] (21 atoms); output b at 0, 10 and every
        // half-integer between (23 atoms). Their union has 21 breakpoints and 41 atoms, more
        // than either output alone holds.
        let lo = Rational::from_int(0);
        let hi = Rational::from_int(10);
        let ints: BTreeSet<Rational> = (0..=10).map(Rational::from_int).collect();
        let mut halves: BTreeSet<Rational> = (0..10)
            .map(|i| Rational::new(2 * i + 1, 2).unwrap())
            .collect();
        halves.insert(lo);
        halves.insert(hi);
        let outputs: BTreeMap<String, PwaVal> = [
            ("a".to_string(), sym_over(ints, lo, hi)),
            ("b".to_string(), sym_over(halves, lo, hi)),
        ]
        .into_iter()
        .collect();
        assert!(outputs.values().all(|p| p.segments.len() <= 23));
        assert_eq!(
            refine_outputs_with_limit(lo, hi, &outputs, 40).unwrap_err(),
            CoreError::SegmentLimitExceeded(40)
        );
        assert_eq!(
            refine_outputs_with_limit(lo, hi, &outputs, 41)
                .unwrap()
                .len(),
            41
        );
        assert!(refine_outputs(lo, hi, &outputs).is_ok());
    }
}
