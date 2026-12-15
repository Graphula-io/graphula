use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use graphula_ir::{
    CmpOp, Condition, Expr, FormulaGraph, MatchCase, Outcome, Rational, RationalError,
    WideRational, WideSum,
};

use crate::engine::{select_outputs, BoundaryKind, StateInput};
use crate::pwa::{first_refusal, is_refusal, prunes, settle_step, CellVal, CoreError, ScalarValue};

pub const DEFAULT_MAX_CELLS_2D: usize = 2048;
/// Hard upper bound on caller-supplied cell limits for the 2D commands that hold every cell
/// (`atlas2d` and those built on it) at untrusted boundaries (FFI/WASM, CLI). `tune2d` has its
/// own, `MAX_TUNE_CELLS_CEILING`.
pub const MAX_CELLS_CEILING: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Point2D {
    pub x: Rational,
    pub y: Rational,
}

impl fmt::Display for Point2D {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// Exact 2D affine function `ax * x + ay * y + c` over rationals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Affine2D {
    pub ax: Rational,
    pub ay: Rational,
    pub c: Rational,
}

impl Affine2D {
    pub fn constant(c: Rational) -> Self {
        Self {
            ax: Rational::ZERO,
            ay: Rational::ZERO,
            c,
        }
    }

    pub fn axis_x() -> Self {
        Self {
            ax: Rational::ONE,
            ay: Rational::ZERO,
            c: Rational::ZERO,
        }
    }

    pub fn axis_y() -> Self {
        Self {
            ax: Rational::ZERO,
            ay: Rational::ONE,
            c: Rational::ZERO,
        }
    }

    pub fn is_constant(self) -> bool {
        self.ax.is_zero() && self.ay.is_zero()
    }

    pub fn eval(self, pt: Point2D) -> Result<Rational, CoreError> {
        let tx = self.ax.checked_mul(pt.x)?;
        let ty = self.ay.checked_mul(pt.y)?;
        Ok(tx.checked_add(ty)?.checked_add(self.c)?)
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, CoreError> {
        Ok(Self {
            ax: self.ax.checked_add(rhs.ax)?,
            ay: self.ay.checked_add(rhs.ay)?,
            c: self.c.checked_add(rhs.c)?,
        })
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, CoreError> {
        Ok(Self {
            ax: self.ax.checked_sub(rhs.ax)?,
            ay: self.ay.checked_sub(rhs.ay)?,
            c: self.c.checked_sub(rhs.c)?,
        })
    }

    pub fn checked_scale(self, factor: Rational) -> Result<Self, CoreError> {
        Ok(Self {
            ax: self.ax.checked_mul(factor)?,
            ay: self.ay.checked_mul(factor)?,
            c: self.c.checked_mul(factor)?,
        })
    }

    pub fn checked_mul_affine(self, rhs: Self) -> Result<Self, CoreError> {
        if self.is_constant() {
            rhs.checked_scale(self.c)
        } else if rhs.is_constant() {
            self.checked_scale(rhs.c)
        } else {
            Err(CoreError::NonAffineSweep(
                "multiplying two expressions that both depend on the active 2D sweep axes is not supported"
                    .to_string(),
            ))
        }
    }

    pub fn to_formula_string(self, x_var: &str, y_var: &str) -> String {
        let mut terms: Vec<(bool, String)> = Vec::new();
        for (coeff, var) in [(self.ax, x_var), (self.ay, y_var)] {
            if !coeff.is_zero() {
                let neg = coeff.is_negative();
                let abs = coeff.checked_abs().unwrap_or(coeff);
                let txt = if abs == Rational::ONE {
                    var.to_string()
                } else {
                    format!("{}*{}", abs, var)
                };
                terms.push((neg, txt));
            }
        }
        if !self.c.is_zero() || terms.is_empty() {
            let neg = self.c.is_negative();
            let abs = self.c.checked_abs().unwrap_or(self.c);
            terms.push((neg, abs.to_exact_string()));
        }
        let mut out = String::new();
        for (idx, (neg, txt)) in terms.into_iter().enumerate() {
            if idx == 0 {
                if neg && txt != "0" {
                    out.push('-');
                }
                out.push_str(&txt);
            } else if neg {
                out.push_str(" - ");
                out.push_str(&txt);
            } else {
                out.push_str(" + ");
                out.push_str(&txt);
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellFormula2D {
    Num(Affine2D),
    Sym(String),
    Set(BTreeSet<String>),
}

impl CellFormula2D {
    pub fn eval_at(&self, pt: Point2D) -> Result<ScalarValue, CoreError> {
        match self {
            CellFormula2D::Num(aff) => Ok(ScalarValue::Num(aff.eval(pt)?)),
            CellFormula2D::Sym(s) => Ok(ScalarValue::Sym(s.clone())),
            CellFormula2D::Set(set) => Ok(ScalarValue::Set(set.clone())),
        }
    }

    pub fn to_formula_string(&self, x_var: &str, y_var: &str) -> String {
        match self {
            CellFormula2D::Num(aff) => aff.to_formula_string(x_var, y_var),
            CellFormula2D::Sym(s) => format!("\"{}\"", s),
            CellFormula2D::Set(set) => {
                let items: Vec<&str> = set.iter().map(|s| s.as_str()).collect();
                format!("{{{}}}", items.join(", "))
            }
        }
    }
}

/// Counter-clockwise non-degenerate convex polygon with exact rational vertices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Polygon {
    pub vertices: Vec<Point2D>,
    min_x: Rational,
    max_x: Rational,
    min_y: Rational,
    max_y: Rational,
}

impl Polygon {
    pub fn rect(
        x_lo: Rational,
        x_hi: Rational,
        y_lo: Rational,
        y_hi: Rational,
    ) -> Result<Self, CoreError> {
        if x_lo >= x_hi || y_lo >= y_hi {
            return Err(CoreError::InvalidRange(format!(
                "2D box requires min < max on both axes, got [{}, {}] x [{}, {}]",
                x_lo, x_hi, y_lo, y_hi
            )));
        }
        Self::from_ccw_vertices(vec![
            Point2D { x: x_lo, y: y_lo },
            Point2D { x: x_hi, y: y_lo },
            Point2D { x: x_hi, y: y_hi },
            Point2D { x: x_lo, y: y_hi },
        ])?
        .ok_or_else(|| CoreError::Internal("degenerate initial rectangle".to_string()))
    }

    pub(crate) fn from_ccw_vertices(raw: Vec<Point2D>) -> Result<Option<Self>, CoreError> {
        Ok(Self::from_ccw_vertices_with_area(raw)?.map(|(poly, _)| poly))
    }

    /// Like [`Polygon::from_ccw_vertices`], also returning the exact area computed during the
    /// positive-area check so callers do not recompute `signed_area2_wide`.
    pub(crate) fn from_ccw_vertices_with_area(
        raw: Vec<Point2D>,
    ) -> Result<Option<(Self, WideRational)>, CoreError> {
        Self::from_ccw_slice_with_area(&raw)
    }

    pub(crate) fn from_ccw_slice_with_area(
        raw: &[Point2D],
    ) -> Result<Option<(Self, WideRational)>, CoreError> {
        // Deduplicate consecutive vertices.
        let mut verts: Vec<Point2D> = Vec::with_capacity(raw.len());
        for &p in raw {
            if verts.last() != Some(&p) {
                verts.push(p);
            }
        }
        if verts.len() > 1 && verts.first() == verts.last() {
            verts.pop();
        }
        // Remove collinear redundant vertices along edges.
        let mut clean = Vec::with_capacity(verts.len());
        let n = verts.len();
        if n < 3 {
            return Ok(None);
        }
        for i in 0..n {
            let prev = verts[(i + n - 1) % n];
            let curr = verts[i];
            let next = verts[(i + 1) % n];
            let dx1 = curr.x.checked_sub(prev.x)?;
            let dy1 = curr.y.checked_sub(prev.y)?;
            let dx2 = next.x.checked_sub(curr.x)?;
            let dy2 = next.y.checked_sub(curr.y)?;
            let cross = dx1.checked_mul(dy2)?.checked_sub(dy1.checked_mul(dx2)?)?;
            if !cross.is_zero() {
                clean.push(curr);
            }
        }
        if clean.len() < 3 {
            return Ok(None);
        }
        let area2 = signed_area2_wide(&clean)?;
        if !area2.is_positive() {
            return Ok(None);
        }
        let area = area2.checked_div(Rational::from_int(2))?;
        Ok(Some((Self::from_verified_ccw_vertices(clean), area)))
    }

    /// Constructs a `Polygon` from already-validated, deduplicated, collinearity-stripped CCW
    /// vertices (at least 3) without recomputing `i128` cross products.
    pub(crate) fn from_verified_ccw_vertices(vertices: Vec<Point2D>) -> Self {
        debug_assert!(vertices.len() >= 3);
        let mut min_x = vertices[0].x;
        let mut max_x = vertices[0].x;
        let mut min_y = vertices[0].y;
        let mut max_y = vertices[0].y;
        for v in &vertices[1..] {
            if v.x < min_x {
                min_x = v.x;
            }
            if v.x > max_x {
                max_x = v.x;
            }
            if v.y < min_y {
                min_y = v.y;
            }
            if v.y > max_y {
                max_y = v.y;
            }
        }
        Self {
            vertices,
            min_x,
            max_x,
            min_y,
            max_y,
        }
    }

    pub fn bounding_box(&self) -> (Rational, Rational, Rational, Rational) {
        (self.min_x, self.max_x, self.min_y, self.max_y)
    }

    pub fn bbox_overlaps_strict(&self, other: &Polygon) -> bool {
        self.min_x < other.max_x
            && other.min_x < self.max_x
            && self.min_y < other.max_y
            && other.min_y < self.max_y
    }

    pub fn bbox_touches(&self, other: &Polygon) -> bool {
        self.min_x <= other.max_x
            && other.min_x <= self.max_x
            && self.min_y <= other.max_y
            && other.min_y <= self.max_y
    }

    /// Exact area summing cross-edge shoelace terms in integers of any size, so high-degree
    /// polygons cannot overflow `i128` during summation (individual edge coordinate products
    /// remain `i128`).
    pub fn wide_area(&self) -> Result<WideRational, CoreError> {
        let a2 = signed_area2_wide(&self.vertices)?;
        Ok(a2.checked_div(Rational::from_int(2))?)
    }

    pub fn area(&self) -> Result<Rational, CoreError> {
        self.wide_area()?
            .to_rational()
            .ok_or(CoreError::Rational(RationalError::Overflow))
    }

    /// Exact vertex centroid — strictly inside any non-degenerate convex polygon.
    /// Sums vertex coordinates in wide integers so partial sums cannot overflow `i128`; returns
    /// `RationalError::Overflow` only when the reduced centroid itself does not fit `i128`.
    pub fn centroid(&self) -> Result<Point2D, CoreError> {
        let mut sx = WideSum::new();
        let mut sy = WideSum::new();
        for v in &self.vertices {
            sx.add(v.x);
            sy.add(v.y);
        }
        let n = Rational::from_int(self.vertices.len() as i128);
        let x = sx
            .total()
            .checked_div(n)?
            .to_rational()
            .ok_or(RationalError::Overflow)?;
        let y = sy
            .total()
            .checked_div(n)?
            .to_rational()
            .ok_or(RationalError::Overflow)?;
        Ok(Point2D { x, y })
    }

    /// Deterministic exact interior witness point strictly inside this convex polygon.
    ///
    /// Returns [`Polygon::centroid`] whenever it fits `i128`. When a high-degree polygon's
    /// full-vertex centroid exceeds `i128`, falls back to the exact centroid of a rotation-
    /// invariant inscribed triangle `(v[i0], v[i1], v[i2])` anchored at the least vertex, which is
    /// strictly inside any non-degenerate convex polygon.
    pub fn interior_witness(&self) -> Result<Point2D, CoreError> {
        match self.centroid() {
            Ok(pt) => Ok(pt),
            Err(CoreError::Rational(RationalError::Overflow)) => {
                let n = self.vertices.len();
                let i0 = (0..n)
                    .min_by_key(|&i| self.vertices[i])
                    .expect("a polygon has at least three vertices");
                let i1 = (i0 + n / 3) % n;
                let i2 = (i0 + (2 * n) / 3) % n;
                let mut sx = WideSum::new();
                let mut sy = WideSum::new();
                for idx in [i0, i1, i2] {
                    sx.add(self.vertices[idx].x);
                    sy.add(self.vertices[idx].y);
                }
                let three = Rational::from_int(3);
                let x = sx
                    .total()
                    .checked_div(three)?
                    .to_rational()
                    .ok_or(RationalError::Overflow)?;
                let y = sy
                    .total()
                    .checked_div(three)?
                    .to_rational()
                    .ok_or(RationalError::Overflow)?;
                Ok(Point2D { x, y })
            }
            Err(e) => Err(e),
        }
    }

    /// Rotates vertices in place so the least vertex is first.
    pub(crate) fn rotate_to_least_vertex(&mut self) {
        if let Some(least) = (0..self.vertices.len()).min_by_key(|&i| self.vertices[i]) {
            self.vertices.rotate_left(least);
        }
    }

    /// The same polygon with its least vertex first. Two polygons with the same vertices in the
    /// same cyclic order then have equal vertex lists.
    pub(crate) fn starting_at_least_vertex(mut self) -> Self {
        self.rotate_to_least_vertex();
        self
    }

    /// Whether `p` lies in the polygon, its edges and vertices included.
    pub(crate) fn contains(&self, p: Point2D) -> Result<bool, CoreError> {
        if p.x < self.min_x || p.x > self.max_x || p.y < self.min_y || p.y > self.max_y {
            return Ok(false);
        }
        let n = self.vertices.len();
        for i in 0..n {
            let a = self.vertices[i];
            let b = self.vertices[(i + 1) % n];
            let cross =
                b.x.checked_sub(a.x)?
                    .checked_mul(p.y.checked_sub(a.y)?)?
                    .checked_sub(b.y.checked_sub(a.y)?.checked_mul(p.x.checked_sub(a.x)?)?)?;
            if cross.is_negative() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Exact Sutherland-Hodgman clip retaining `{ (x, y) : a*x + b*y + c >= 0 }`.
    pub fn clip_halfspace(
        &self,
        a: Rational,
        b: Rational,
        c: Rational,
    ) -> Result<Option<Polygon>, CoreError> {
        let n = self.vertices.len();
        let mut vals = Vec::with_capacity(n);
        let mut all_in = true;
        let mut all_out = true;
        for v in &self.vertices {
            let val = a
                .checked_mul(v.x)?
                .checked_add(b.checked_mul(v.y)?)?
                .checked_add(c)?;
            if val < Rational::ZERO {
                all_in = false;
            }
            if val > Rational::ZERO {
                all_out = false;
            }
            vals.push(val);
        }
        if all_in {
            return Ok(Some(self.clone()));
        }
        if all_out {
            return Ok(None);
        }

        let mut out = Vec::with_capacity(n + 1);
        for i in 0..n {
            let j = (i + 1) % n;
            let p = self.vertices[i];
            let q = self.vertices[j];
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
        Self::from_ccw_vertices(out)
    }

    /// Splits `self` along line `a*x + b*y + c = 0` into `(>= 0 side, <= 0 side)`.
    pub fn split_by_line(
        &self,
        a: Rational,
        b: Rational,
        c: Rational,
    ) -> Result<(Option<Polygon>, Option<Polygon>), CoreError> {
        let n = self.vertices.len();
        let mut vals = Vec::with_capacity(n);
        let mut has_pos = false;
        let mut has_neg = false;
        for v in &self.vertices {
            let val = a
                .checked_mul(v.x)?
                .checked_add(b.checked_mul(v.y)?)?
                .checked_add(c)?;
            if val.is_positive() {
                has_pos = true;
            } else if val.is_negative() {
                has_neg = true;
            }
            vals.push(val);
        }
        if !has_neg {
            if !has_pos {
                return Ok((Some(self.clone()), Some(self.clone())));
            }
            return Ok((Some(self.clone()), None));
        }
        if !has_pos {
            return Ok((None, Some(self.clone())));
        }

        let mut pos_out = Vec::with_capacity(n + 1);
        let mut neg_out = Vec::with_capacity(n + 1);
        for i in 0..n {
            let j = (i + 1) % n;
            let p = self.vertices[i];
            let q = self.vertices[j];
            let vp = vals[i];
            let vq = vals[j];
            if vp >= Rational::ZERO {
                pos_out.push(p);
            }
            if vp <= Rational::ZERO {
                neg_out.push(p);
            }
            if (vp.is_positive() && vq.is_negative()) || (vp.is_negative() && vq.is_positive()) {
                let denom = vp.checked_sub(vq)?;
                let t = vp.checked_div(denom)?;
                let ix = p.x.checked_add(t.checked_mul(q.x.checked_sub(p.x)?)?)?;
                let iy = p.y.checked_add(t.checked_mul(q.y.checked_sub(p.y)?)?)?;
                let inter = Point2D { x: ix, y: iy };
                pos_out.push(inter);
                neg_out.push(inter);
            }
        }
        Ok((
            Self::from_ccw_vertices(pos_out)?,
            Self::from_ccw_vertices(neg_out)?,
        ))
    }

    /// Splits `self` along line `a*x + b*y + c = 0` into `(<= 0 half, >= 0 half)`.
    pub(crate) fn split_halfspaces(
        &self,
        a: Rational,
        b: Rational,
        c: Rational,
    ) -> Result<(Option<Polygon>, Option<Polygon>), CoreError> {
        let (ge_zero, le_zero) = self.split_by_line(a, b, c)?;
        Ok((le_zero, ge_zero))
    }

    /// Exact intersection of two convex CCW polygons via half-plane clipping.
    pub fn intersect(&self, other: &Polygon) -> Result<Option<Polygon>, CoreError> {
        if !self.bbox_overlaps_strict(other) {
            return Ok(None);
        }
        let mut cur = self.clone();
        let m = other.vertices.len();
        for i in 0..m {
            let p = other.vertices[i];
            let q = other.vertices[(i + 1) % m];
            // Inward half-plane of CCW edge (p -> q): (p.y - q.y)*x + (q.x - p.x)*y + (p.x*q.y - q.x*p.y) >= 0
            let a = p.y.checked_sub(q.y)?;
            let b = q.x.checked_sub(p.x)?;
            let c = p.x.checked_mul(q.y)?.checked_sub(q.x.checked_mul(p.y)?)?;
            match cur.clip_halfspace(a, b, c)? {
                Some(next) => cur = next,
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }
}

fn signed_area2_wide(verts: &[Point2D]) -> Result<WideRational, CoreError> {
    let mut sum = WideSum::new();
    let n = verts.len();
    for i in 0..n {
        let a = verts[i];
        let b = verts[(i + 1) % n];
        let pos = a.x.checked_mul(b.y)?;
        let neg = b.x.checked_mul(a.y)?.checked_neg()?;
        sum.add(pos);
        sum.add(neg);
    }
    Ok(sum.total())
}

/// Finds a positive-length collinear shared boundary segment between two convex polygons.
///
/// The segment is returned in the direction of `p`'s counter-clockwise boundary, so `p` lies to its
/// left and `q` to its right when the two polygons do not overlap.
pub fn shared_edge(p: &Polygon, q: &Polygon) -> Result<Option<(Point2D, Point2D)>, CoreError> {
    if !p.bbox_touches(q) {
        return Ok(None);
    }
    let np = p.vertices.len();
    let nq = q.vertices.len();
    for i in 0..np {
        let a1 = p.vertices[i];
        let a2 = p.vertices[(i + 1) % np];
        let dx = a2.x.checked_sub(a1.x)?;
        let dy = a2.y.checked_sub(a1.y)?;
        for j in 0..nq {
            let b1 = q.vertices[j];
            let b2 = q.vertices[(j + 1) % nq];
            // Check collinearity of b1 and b2 with line (a1, a2).
            let c1 = dx
                .checked_mul(b1.y.checked_sub(a1.y)?)?
                .checked_sub(dy.checked_mul(b1.x.checked_sub(a1.x)?)?)?;
            if !c1.is_zero() {
                continue;
            }
            let c2 = dx
                .checked_mul(b2.y.checked_sub(a1.y)?)?
                .checked_sub(dy.checked_mul(b2.x.checked_sub(a1.x)?)?)?;
            if !c2.is_zero() {
                continue;
            }
            // Parameterize along line `a1 + t*(a2 - a1)` using the non-zero axis.
            let (tb1, tb2) = if !dx.is_zero() {
                (
                    b1.x.checked_sub(a1.x)?.checked_div(dx)?,
                    b2.x.checked_sub(a1.x)?.checked_div(dx)?,
                )
            } else {
                (
                    b1.y.checked_sub(a1.y)?.checked_div(dy)?,
                    b2.y.checked_sub(a1.y)?.checked_div(dy)?,
                )
            };
            let lo = Rational::ZERO.max(tb1.min(tb2));
            let hi = Rational::ONE.min(tb1.max(tb2));
            if lo < hi {
                let e1 = Point2D {
                    x: a1.x.checked_add(lo.checked_mul(dx)?)?,
                    y: a1.y.checked_add(lo.checked_mul(dy)?)?,
                };
                let e2 = Point2D {
                    x: a1.x.checked_add(hi.checked_mul(dx)?)?,
                    y: a1.y.checked_add(hi.checked_mul(dy)?)?,
                };
                return Ok(Some((e1, e2)));
            }
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PolyCell<T> {
    polygon: Polygon,
    value: T,
}

type Pwa2DNum = Vec<PolyCell<CellVal<Affine2D>>>;
type Pwa2DVal = Vec<PolyCell<CellVal<CellFormula2D>>>;
type Pwa2DBool = Vec<PolyCell<CellVal<bool>>>;

fn check_limit(len: usize, max_cells: usize) -> Result<(), CoreError> {
    if len > max_cells {
        Err(CoreError::CellLimitExceeded(max_cells))
    } else {
        Ok(())
    }
}

fn merge_meta<A, B>(a: &CellVal<A>, b: &CellVal<B>) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut branches = a.branches.clone();
    branches.extend(b.branches.iter().cloned());
    let mut citations = a.citations.clone();
    citations.extend(b.citations.iter().cloned());
    (branches, citations)
}

fn combine_2d<A, B, C, F>(
    a: &[PolyCell<A>],
    b: &[PolyCell<B>],
    max_cells: usize,
    mut f: F,
) -> Result<Vec<PolyCell<C>>, CoreError>
where
    F: FnMut(Polygon, &A, &B) -> Result<Vec<PolyCell<C>>, CoreError>,
{
    let mut out = Vec::new();
    for ca in a {
        for cb in b {
            if let Some(inter) = ca.polygon.intersect(&cb.polygon)? {
                out.extend(f(inter, &ca.value, &cb.value)?);
                check_limit(out.len(), max_cells)?;
            }
        }
    }
    Ok(out)
}

fn num2d_to_val(cells: Pwa2DNum) -> Pwa2DVal {
    cells
        .into_iter()
        .map(|c| PolyCell {
            polygon: c.polygon,
            value: CellVal::with_provenance(
                c.value.outcome.map(CellFormula2D::Num),
                c.value.branches,
                c.value.citations,
            ),
        })
        .collect()
}

fn val2d_as_num(cells: &Pwa2DVal) -> Result<Pwa2DNum, CoreError> {
    let mut out = Vec::with_capacity(cells.len());
    for c in cells {
        let outcome = match &c.value.outcome {
            Outcome::Determined(CellFormula2D::Num(aff)) => Outcome::Determined(*aff),
            Outcome::Determined(other) => {
                return Err(CoreError::TypeMismatch(format!(
                    "expected numeric 2D formula, got {}",
                    other.to_formula_string("x", "y")
                )))
            }
            Outcome::Unresolved(m) => Outcome::Unresolved(m.clone()),
            Outcome::OutsideScope(b) => Outcome::OutsideScope(b.clone()),
        };
        out.push(PolyCell {
            polygon: c.polygon.clone(),
            value: CellVal::with_provenance(
                outcome,
                c.value.branches.clone(),
                c.value.citations.clone(),
            ),
        });
    }
    Ok(out)
}

/// An `and` (`settles` is `false`) or an `or` (`settles` is `true`) of two conditions over the
/// same box; see [`settle_step`] for the value on each piece.
///
/// The two sets of cells are overlaid, which cuts every cell of one along the cells of the other.
/// A cut is kept only where it separates two different values. A cell of `a` whose pieces all
/// received one value stays whole, and so does a cell of `b`. Both cannot be done at once, so
/// the side that leaves fewer cells is used. The value at every point is the same either way.
/// Only the convex cells that represent it differ.
fn settle_2d(
    a: &Pwa2DBool,
    b: &Pwa2DBool,
    settles: bool,
    max_cells: usize,
) -> Result<Pwa2DBool, CoreError> {
    // by_a[i] holds the pieces of a[i], and by_b[j] the pieces of b[j]: (other index, polygon, value).
    let mut by_a: Vec<Vec<(usize, Polygon, CellVal<bool>)>> = vec![Vec::new(); a.len()];
    let mut by_b: Vec<Vec<(usize, Polygon, CellVal<bool>)>> = vec![Vec::new(); b.len()];
    let mut pieces = 0usize;
    for (i, ca) in a.iter().enumerate() {
        for (j, cb) in b.iter().enumerate() {
            // Clipping one polygon by the other does different arithmetic from clipping the
            // other by the one, and one can leave `i128` where the other does not. Trying both
            // keeps the answer from depending on which operand was written first.
            let inter = match ca.polygon.intersect(&cb.polygon) {
                Err(CoreError::Rational(_)) => cb.polygon.intersect(&ca.polygon)?,
                other => other?,
            };
            if let Some(inter) = inter {
                let value = settle_step(&ca.value, &cb.value, settles);
                by_a[i].push((j, inter.clone(), value.clone()));
                by_b[j].push((i, inter, value));
                pieces += 1;
                check_limit(pieces, max_cells)?;
            }
        }
    }
    let uniform =
        |group: &[(usize, Polygon, CellVal<bool>)]| group.windows(2).all(|w| w[0].2 == w[1].2);
    let cells_left = |groups: &[Vec<(usize, Polygon, CellVal<bool>)>]| -> usize {
        groups
            .iter()
            .map(|g| if uniform(g) { g.len().min(1) } else { g.len() })
            .sum()
    };
    let (whole, groups) = if cells_left(&by_b) < cells_left(&by_a) {
        (b, by_b)
    } else {
        (a, by_a)
    };
    let mut out = Vec::new();
    for (cell, group) in whole.iter().zip(groups) {
        if group.len() > 1 && uniform(&group) {
            out.push(PolyCell {
                polygon: cell.polygon.clone(),
                value: group[0].2.clone(),
            });
        } else {
            out.extend(
                group
                    .into_iter()
                    .map(|(_, polygon, value)| PolyCell { polygon, value }),
            );
        }
    }
    Ok(out)
}

fn has_true_2d(b: &Pwa2DBool) -> bool {
    b.iter()
        .any(|c| matches!(c.value.outcome, Outcome::Determined(true)))
}

fn has_false_2d(b: &Pwa2DBool) -> bool {
    b.iter()
        .any(|c| matches!(c.value.outcome, Outcome::Determined(false)))
}

struct Eval2DCtx<'a> {
    axis_x: &'a str,
    axis_y: &'a str,
    domain: Polygon,
    max_cells: usize,
    circumstances: &'a BTreeMap<String, Option<String>>,
    set_circumstances: &'a BTreeMap<String, Option<BTreeSet<String>>>,
    fixed_params: &'a BTreeMap<String, Option<Rational>>,
    node_values: BTreeMap<String, Pwa2DVal>,
}

impl<'a> Eval2DCtx<'a> {
    fn const_val(&self, v: CellVal<CellFormula2D>) -> Pwa2DVal {
        vec![PolyCell {
            polygon: self.domain.clone(),
            value: v,
        }]
    }

    fn const_bool(&self, v: bool) -> Pwa2DBool {
        vec![PolyCell {
            polygon: self.domain.clone(),
            value: CellVal::new(Outcome::Determined(v)),
        }]
    }

    /// An `and` (`settles` is `false`) or an `or` (`settles` is `true`) over all its operands,
    /// with the same result at every point in whatever order they were written.
    ///
    /// An operand that settles the condition over the whole box and cites nothing prunes the
    /// others: they are not overlaid, and a refusal met in one of them is dropped. Otherwise
    /// every operand is overlaid, and a refusal in any of them is the result.
    fn settle(&self, args: &[Condition], settles: bool) -> Result<Pwa2DBool, CoreError> {
        let mut values: Vec<Pwa2DBool> = Vec::with_capacity(args.len());
        let mut refusals: Vec<CoreError> = Vec::new();
        for c in args {
            match self.eval_cond(c) {
                Ok(v) if v.iter().all(|cell| prunes(&cell.value, settles)) => {
                    return Ok(self.const_bool(settles));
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
            acc = settle_2d(&acc, &next, settles, self.max_cells)?;
        }
        Ok(acc)
    }

    fn eval_cond(&self, cond: &Condition) -> Result<Pwa2DBool, CoreError> {
        match cond {
            Condition::Cmp { op, lhs, rhs } => {
                let l = val2d_as_num(&self.eval_expr(lhs)?)?;
                let r = val2d_as_num(&self.eval_expr(rhs)?)?;
                combine_2d(&l, &r, self.max_cells, |poly, va, vb| {
                    let (branches, citations) = merge_meta(va, vb);
                    match (&va.outcome, &vb.outcome) {
                        (Outcome::Determined(fa), Outcome::Determined(fb)) => {
                            let d = fa.checked_sub(*fb)?;
                            if d.is_constant() {
                                let res = match op {
                                    CmpOp::Lt => d.c < Rational::ZERO,
                                    CmpOp::Le => d.c <= Rational::ZERO,
                                    CmpOp::Eq => d.c == Rational::ZERO,
                                    CmpOp::Ge => d.c >= Rational::ZERO,
                                    CmpOp::Gt => d.c > Rational::ZERO,
                                };
                                return Ok(vec![PolyCell {
                                    polygon: poly,
                                    value: CellVal::with_provenance(
                                        Outcome::Determined(res),
                                        branches,
                                        citations,
                                    ),
                                }]);
                            }
                            if *op == CmpOp::Eq {
                                // Non-trivial line has measure zero in 2D.
                                return Ok(vec![PolyCell {
                                    polygon: poly,
                                    value: CellVal::with_provenance(
                                        Outcome::Determined(false),
                                        branches,
                                        citations,
                                    ),
                                }]);
                            }
                            let (pos_poly, neg_poly) = poly.split_by_line(d.ax, d.ay, d.c)?;
                            let pos_truth = matches!(op, CmpOp::Gt | CmpOp::Ge);
                            let mut cells = Vec::new();
                            if let Some(pp) = pos_poly {
                                cells.push(PolyCell {
                                    polygon: pp,
                                    value: CellVal::with_provenance(
                                        Outcome::Determined(pos_truth),
                                        branches.clone(),
                                        citations.clone(),
                                    ),
                                });
                            }
                            if let Some(np) = neg_poly {
                                cells.push(PolyCell {
                                    polygon: np,
                                    value: CellVal::with_provenance(
                                        Outcome::Determined(!pos_truth),
                                        branches,
                                        citations,
                                    ),
                                });
                            }
                            Ok(cells)
                        }
                        _ => {
                            let outcome = Outcome::combine(
                                va.outcome.clone(),
                                vb.outcome.clone(),
                                |_, _| Ok::<bool, CoreError>(false),
                            )?;
                            Ok(vec![PolyCell {
                                polygon: poly,
                                value: CellVal::with_provenance(outcome, branches, citations),
                            }])
                        }
                    }
                })
            }
            Condition::SymEq { expr, value } => {
                let v = self.eval_expr(expr)?;
                let mut out = Vec::with_capacity(v.len());
                for c in v {
                    let outcome = match c.value.outcome {
                        Outcome::Determined(CellFormula2D::Sym(s)) => {
                            Outcome::Determined(s == *value)
                        }
                        Outcome::Determined(other) => {
                            return Err(CoreError::TypeMismatch(format!(
                                "sym_eq expects sym, got {}",
                                other.to_formula_string(self.axis_x, self.axis_y)
                            )))
                        }
                        Outcome::Unresolved(m) => Outcome::Unresolved(m),
                        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                    };
                    out.push(PolyCell {
                        polygon: c.polygon,
                        value: CellVal::with_provenance(
                            outcome,
                            c.value.branches,
                            c.value.citations,
                        ),
                    });
                }
                Ok(out)
            }
            Condition::SymIn { expr, values } => {
                let v = self.eval_expr(expr)?;
                let mut out = Vec::with_capacity(v.len());
                for c in v {
                    let outcome = match c.value.outcome {
                        Outcome::Determined(CellFormula2D::Sym(s)) => {
                            Outcome::Determined(values.contains(&s))
                        }
                        Outcome::Determined(other) => {
                            return Err(CoreError::TypeMismatch(format!(
                                "sym_in expects sym, got {}",
                                other.to_formula_string(self.axis_x, self.axis_y)
                            )))
                        }
                        Outcome::Unresolved(m) => Outcome::Unresolved(m),
                        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                    };
                    out.push(PolyCell {
                        polygon: c.polygon,
                        value: CellVal::with_provenance(
                            outcome,
                            c.value.branches,
                            c.value.citations,
                        ),
                    });
                }
                Ok(out)
            }
            Condition::HasTag { expr, tag } => {
                let v = self.eval_expr(expr)?;
                let mut out = Vec::with_capacity(v.len());
                for c in v {
                    let outcome = match c.value.outcome {
                        Outcome::Determined(CellFormula2D::Set(set)) => {
                            Outcome::Determined(set.contains(tag))
                        }
                        Outcome::Determined(other) => {
                            return Err(CoreError::TypeMismatch(format!(
                                "has_tag expects set, got {}",
                                other.to_formula_string(self.axis_x, self.axis_y)
                            )))
                        }
                        Outcome::Unresolved(m) => Outcome::Unresolved(m),
                        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                    };
                    out.push(PolyCell {
                        polygon: c.polygon,
                        value: CellVal::with_provenance(
                            outcome,
                            c.value.branches,
                            c.value.citations,
                        ),
                    });
                }
                Ok(out)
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
                Ok(vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(outcome),
                }])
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
                Ok(vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(outcome),
                }])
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
                Ok(vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(outcome),
                }])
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
                Ok(vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(outcome),
                }])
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
                Ok(vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(outcome),
                }])
            }
            Condition::ParamMissing(name) => {
                let missing = if name == self.axis_x || name == self.axis_y {
                    false
                } else {
                    self.fixed_params.get(name).copied().flatten().is_none()
                };
                Ok(self.const_bool(missing))
            }
            Condition::And(args) => self.settle(args, false),
            Condition::Or(args) => self.settle(args, true),
            Condition::Not(inner) => {
                let v = self.eval_cond(inner)?;
                Ok(v.into_iter()
                    .map(|c| PolyCell {
                        polygon: c.polygon,
                        value: CellVal::with_provenance(
                            c.value.outcome.map(|b| !b),
                            c.value.branches,
                            c.value.citations,
                        ),
                    })
                    .collect())
            }
        }
    }

    fn eval_minmax(&self, a: &Pwa2DNum, b: &Pwa2DNum, is_min: bool) -> Result<Pwa2DNum, CoreError> {
        combine_2d(a, b, self.max_cells, |poly, va, vb| {
            let (branches, citations) = merge_meta(va, vb);
            match (&va.outcome, &vb.outcome) {
                (Outcome::Determined(fa), Outcome::Determined(fb)) => {
                    let d = fa.checked_sub(*fb)?;
                    if d.is_constant() {
                        let pick_a = if is_min {
                            d.c <= Rational::ZERO
                        } else {
                            d.c >= Rational::ZERO
                        };
                        let chosen = if pick_a { *fa } else { *fb };
                        return Ok(vec![PolyCell {
                            polygon: poly,
                            value: CellVal::with_provenance(
                                Outcome::Determined(chosen),
                                branches,
                                citations,
                            ),
                        }]);
                    }
                    let (pos_poly, neg_poly) = poly.split_by_line(d.ax, d.ay, d.c)?;
                    // On pos_poly: fa >= fb; on neg_poly: fa <= fb.
                    let pos_f = if is_min { *fb } else { *fa };
                    let neg_f = if is_min { *fa } else { *fb };
                    let mut cells = Vec::new();
                    if let Some(pp) = pos_poly {
                        cells.push(PolyCell {
                            polygon: pp,
                            value: CellVal::with_provenance(
                                Outcome::Determined(pos_f),
                                branches.clone(),
                                citations.clone(),
                            ),
                        });
                    }
                    if let Some(np) = neg_poly {
                        cells.push(PolyCell {
                            polygon: np,
                            value: CellVal::with_provenance(
                                Outcome::Determined(neg_f),
                                branches,
                                citations,
                            ),
                        });
                    }
                    Ok(cells)
                }
                _ => {
                    let outcome =
                        Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, _| {
                            Ok::<Affine2D, CoreError>(x)
                        })?;
                    Ok(vec![PolyCell {
                        polygon: poly,
                        value: CellVal::with_provenance(outcome, branches, citations),
                    }])
                }
            }
        })
    }

    fn apply_when(
        &self,
        cond: &Pwa2DBool,
        then_tag: Option<String>,
        else_tag: Option<String>,
        then_v: Option<&Pwa2DVal>,
        else_v: Option<&Pwa2DVal>,
    ) -> Result<Pwa2DVal, CoreError> {
        let mut out = Vec::new();
        for cc in cond {
            match &cc.value.outcome {
                Outcome::Determined(true) => {
                    let tv = then_v
                        .ok_or_else(|| CoreError::Internal("missing 2D then branch".to_string()))?;
                    for tc in tv {
                        if let Some(inter) = cc.polygon.intersect(&tc.polygon)? {
                            let (mut branches, citations) = merge_meta(&cc.value, &tc.value);
                            if let Some(tag) = &then_tag {
                                branches.insert(tag.clone());
                            }
                            out.push(PolyCell {
                                polygon: inter,
                                value: CellVal::with_provenance(
                                    tc.value.outcome.clone(),
                                    branches,
                                    citations,
                                ),
                            });
                            check_limit(out.len(), self.max_cells)?;
                        }
                    }
                }
                Outcome::Determined(false) => {
                    let ev = else_v
                        .ok_or_else(|| CoreError::Internal("missing 2D else branch".to_string()))?;
                    for ec in ev {
                        if let Some(inter) = cc.polygon.intersect(&ec.polygon)? {
                            let (mut branches, citations) = merge_meta(&cc.value, &ec.value);
                            if let Some(tag) = &else_tag {
                                branches.insert(tag.clone());
                            }
                            out.push(PolyCell {
                                polygon: inter,
                                value: CellVal::with_provenance(
                                    ec.value.outcome.clone(),
                                    branches,
                                    citations,
                                ),
                            });
                            check_limit(out.len(), self.max_cells)?;
                        }
                    }
                }
                Outcome::Unresolved(m) => out.push(PolyCell {
                    polygon: cc.polygon.clone(),
                    value: CellVal::with_provenance(
                        Outcome::Unresolved(m.clone()),
                        cc.value.branches.clone(),
                        cc.value.citations.clone(),
                    ),
                }),
                Outcome::OutsideScope(b) => out.push(PolyCell {
                    polygon: cc.polygon.clone(),
                    value: CellVal::with_provenance(
                        Outcome::OutsideScope(b.clone()),
                        cc.value.branches.clone(),
                        cc.value.citations.clone(),
                    ),
                }),
            }
        }
        Ok(out)
    }

    /// Iterative `first_match` (stack depth independent of case count) with the
    /// same cone-of-influence short-circuiting as the recursive formulation.
    fn eval_first_match(
        &self,
        label: Option<&str>,
        cases: &[MatchCase],
        default_expr: &Expr,
    ) -> Result<Pwa2DVal, CoreError> {
        let mut pieces = Vec::new();
        let mut reached_default = true;
        for case in cases {
            let c = self.eval_cond(&case.cond)?;
            let t = if has_true_2d(&c) {
                Some(self.eval_expr(&case.then_expr)?)
            } else {
                None
            };
            let need_else = has_false_2d(&c);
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
                for c in &mut def {
                    c.value.branches.insert(tag.clone());
                }
            }
            Some(def)
        } else {
            None
        };
        while let Some((c, t_tag, t)) = pieces.pop() {
            acc = Some(self.apply_when(&c, t_tag, None, t.as_ref(), acc.as_ref())?);
        }
        acc.ok_or_else(|| CoreError::Internal("first_match produced no value".to_string()))
    }

    fn eval_expr(&self, expr: &Expr) -> Result<Pwa2DVal, CoreError> {
        match expr {
            Expr::Const(r) => Ok(self.const_val(CellVal::new(Outcome::Determined(
                CellFormula2D::Num(Affine2D::constant(*r)),
            )))),
            Expr::Sym(s) => Ok(self.const_val(CellVal::new(Outcome::Determined(
                CellFormula2D::Sym(s.clone()),
            )))),
            Expr::Tags(set) => Ok(self.const_val(CellVal::new(Outcome::Determined(
                CellFormula2D::Set(set.clone()),
            )))),
            Expr::Param(name) => {
                if name == self.axis_x {
                    Ok(
                        self.const_val(CellVal::new(Outcome::Determined(CellFormula2D::Num(
                            Affine2D::axis_x(),
                        )))),
                    )
                } else if name == self.axis_y {
                    Ok(
                        self.const_val(CellVal::new(Outcome::Determined(CellFormula2D::Num(
                            Affine2D::axis_y(),
                        )))),
                    )
                } else {
                    match self.fixed_params.get(name).copied().flatten() {
                        Some(v) => Ok(self.const_val(CellVal::new(Outcome::Determined(
                            CellFormula2D::Num(Affine2D::constant(v)),
                        )))),
                        None => Ok(self.const_val(CellVal::new(Outcome::Unresolved(name.clone())))),
                    }
                }
            }
            Expr::Ref(nid) => self.node_values.get(nid).cloned().ok_or_else(|| {
                CoreError::Internal(format!("node '{}' evaluated before definition", nid))
            }),
            Expr::Add(a, b) => {
                let la = val2d_as_num(&self.eval_expr(a)?)?;
                let rb = val2d_as_num(&self.eval_expr(b)?)?;
                Ok(num2d_to_val(combine_2d(
                    &la,
                    &rb,
                    self.max_cells,
                    |poly, va, vb| {
                        let (branches, citations) = merge_meta(va, vb);
                        let outcome =
                            Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
                                x.checked_add(y)
                            })?;
                        Ok(vec![PolyCell {
                            polygon: poly,
                            value: CellVal::with_provenance(outcome, branches, citations),
                        }])
                    },
                )?))
            }
            Expr::Sub(a, b) => {
                let la = val2d_as_num(&self.eval_expr(a)?)?;
                let rb = val2d_as_num(&self.eval_expr(b)?)?;
                Ok(num2d_to_val(combine_2d(
                    &la,
                    &rb,
                    self.max_cells,
                    |poly, va, vb| {
                        let (branches, citations) = merge_meta(va, vb);
                        let outcome =
                            Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
                                x.checked_sub(y)
                            })?;
                        Ok(vec![PolyCell {
                            polygon: poly,
                            value: CellVal::with_provenance(outcome, branches, citations),
                        }])
                    },
                )?))
            }
            Expr::Scale { factor, expr } => {
                let inner = val2d_as_num(&self.eval_expr(expr)?)?;
                let mut out = Vec::with_capacity(inner.len());
                for c in inner {
                    let outcome = c.value.outcome.try_map(|aff| aff.checked_scale(*factor))?;
                    out.push(PolyCell {
                        polygon: c.polygon,
                        value: CellVal::with_provenance(
                            outcome,
                            c.value.branches,
                            c.value.citations,
                        ),
                    });
                }
                Ok(num2d_to_val(out))
            }
            Expr::Mul(a, b) => {
                let la = val2d_as_num(&self.eval_expr(a)?)?;
                let rb = val2d_as_num(&self.eval_expr(b)?)?;
                Ok(num2d_to_val(combine_2d(
                    &la,
                    &rb,
                    self.max_cells,
                    |poly, va, vb| {
                        let (branches, citations) = merge_meta(va, vb);
                        let outcome =
                            Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
                                x.checked_mul_affine(y)
                            })?;
                        Ok(vec![PolyCell {
                            polygon: poly,
                            value: CellVal::with_provenance(outcome, branches, citations),
                        }])
                    },
                )?))
            }
            Expr::Min(args) => {
                let mut acc = val2d_as_num(&self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = val2d_as_num(&self.eval_expr(e)?)?;
                    acc = self.eval_minmax(&acc, &rhs, true)?;
                }
                Ok(num2d_to_val(acc))
            }
            Expr::Max(args) => {
                let mut acc = val2d_as_num(&self.eval_expr(&args[0])?)?;
                for e in &args[1..] {
                    let rhs = val2d_as_num(&self.eval_expr(e)?)?;
                    acc = self.eval_minmax(&acc, &rhs, false)?;
                }
                Ok(num2d_to_val(acc))
            }
            Expr::Clamp { expr, min, max } => {
                let val = val2d_as_num(&self.eval_expr(expr)?)?;
                let min_c = vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(Outcome::Determined(Affine2D::constant(*min))),
                }];
                let max_c = vec![PolyCell {
                    polygon: self.domain.clone(),
                    value: CellVal::new(Outcome::Determined(Affine2D::constant(*max))),
                }];
                let floored = self.eval_minmax(&val, &min_c, false)?;
                Ok(num2d_to_val(self.eval_minmax(&floored, &max_c, true)?))
            }
            Expr::TagIf { label, cond, tag } => {
                let c = self.eval_cond(cond)?;
                let mut out = Vec::with_capacity(c.len());
                for cell in c {
                    let mut branches = cell.value.branches;
                    let outcome = match cell.value.outcome {
                        Outcome::Determined(true) => {
                            if let Some(lbl) = label {
                                branches.insert(format!("{}:on", lbl));
                            }
                            let mut s = BTreeSet::new();
                            s.insert(tag.clone());
                            Outcome::Determined(CellFormula2D::Set(s))
                        }
                        Outcome::Determined(false) => {
                            if let Some(lbl) = label {
                                branches.insert(format!("{}:off", lbl));
                            }
                            Outcome::Determined(CellFormula2D::Set(BTreeSet::new()))
                        }
                        Outcome::Unresolved(m) => Outcome::Unresolved(m),
                        Outcome::OutsideScope(b) => Outcome::OutsideScope(b),
                    };
                    out.push(PolyCell {
                        polygon: cell.polygon,
                        value: CellVal::with_provenance(outcome, branches, cell.value.citations),
                    });
                }
                Ok(out)
            }
            Expr::SetUnion(args) => {
                let mut acc = self.eval_expr(&args[0])?;
                for e in &args[1..] {
                    let rhs = self.eval_expr(e)?;
                    acc = combine_2d(&acc, &rhs, self.max_cells, |poly, va, vb| {
                        let (branches, citations) = merge_meta(va, vb);
                        let outcome = Outcome::combine(
                            va.outcome.clone(),
                            vb.outcome.clone(),
                            |x, y| match (x, y) {
                                (CellFormula2D::Set(mut sa), CellFormula2D::Set(sb)) => {
                                    sa.extend(sb);
                                    Ok(CellFormula2D::Set(sa))
                                }
                                _ => Err(CoreError::TypeMismatch(
                                    "set_union expects set operands".to_string(),
                                )),
                            },
                        )?;
                        Ok(vec![PolyCell {
                            polygon: poly,
                            value: CellVal::with_provenance(outcome, branches, citations),
                        }])
                    })?;
                }
                Ok(acc)
            }
            Expr::SetDiff(a, b) => {
                let la = self.eval_expr(a)?;
                let rb = self.eval_expr(b)?;
                combine_2d(&la, &rb, self.max_cells, |poly, va, vb| {
                    let (branches, citations) = merge_meta(va, vb);
                    let outcome =
                        Outcome::combine(va.outcome.clone(), vb.outcome.clone(), |x, y| {
                            match (x, y) {
                                (CellFormula2D::Set(sa), CellFormula2D::Set(sb)) => {
                                    Ok(CellFormula2D::Set(sa.difference(&sb).cloned().collect()))
                                }
                                _ => Err(CoreError::TypeMismatch(
                                    "set_diff expects set operands".to_string(),
                                )),
                            }
                        })?;
                    Ok(vec![PolyCell {
                        polygon: poly,
                        value: CellVal::with_provenance(outcome, branches, citations),
                    }])
                })
            }
            Expr::When {
                label,
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.eval_cond(cond)?;
                let t = if has_true_2d(&c) {
                    Some(self.eval_expr(then_expr)?)
                } else {
                    None
                };
                let e = if has_false_2d(&c) {
                    Some(self.eval_expr(else_expr)?)
                } else {
                    None
                };
                let t_tag = label.as_ref().map(|l| format!("{}:then", l));
                let e_tag = label.as_ref().map(|l| format!("{}:else", l));
                self.apply_when(&c, t_tag, e_tag, t.as_ref(), e.as_ref())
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
                let inp = val2d_as_num(&self.eval_expr(input)?)?;
                let mut tier_starts: Vec<(Rational, Option<Rational>, Rational, Rational, String)> =
                    Vec::new();
                let mut prev_cap = Rational::ZERO;
                let mut accum_tax = Rational::ZERO;
                for (idx, t) in tiers.iter().enumerate() {
                    let name = t
                        .label
                        .clone()
                        .unwrap_or_else(|| format!("tier_{}", idx + 1));
                    tier_starts.push((prev_cap, t.up_to, t.rate, accum_tax, name));
                    if let Some(cap) = t.up_to {
                        let width = cap.checked_sub(prev_cap)?;
                        accum_tax = accum_tax.checked_add(width.checked_mul(t.rate)?)?;
                        prev_cap = cap;
                    }
                }
                let mut thresholds = vec![Rational::ZERO];
                for t in tiers {
                    if let Some(cap) = t.up_to {
                        thresholds.push(cap);
                    }
                }
                let mut out = Vec::new();
                for cell in inp {
                    match &cell.value.outcome {
                        Outcome::Determined(aff) => {
                            let mut pieces = vec![cell.polygon.clone()];
                            if !aff.is_constant() {
                                for thresh in &thresholds {
                                    let c_line = aff.c.checked_sub(*thresh)?;
                                    let mut next_pieces = Vec::new();
                                    for p in pieces {
                                        let (pos, neg) = p.split_by_line(aff.ax, aff.ay, c_line)?;
                                        if let Some(pp) = pos {
                                            next_pieces.push(pp);
                                        }
                                        if let Some(np) = neg {
                                            next_pieces.push(np);
                                        }
                                    }
                                    check_limit(next_pieces.len() + out.len(), self.max_cells)?;
                                    pieces = next_pieces;
                                }
                            }
                            for p in pieces {
                                let mid = p.interior_witness()?;
                                let u_val = aff.eval(mid)?;
                                let mut branches = cell.value.branches.clone();
                                let res_aff = if u_val <= Rational::ZERO {
                                    if let Some(lbl) = label {
                                        branches.insert(format!("{}:zero", lbl));
                                    }
                                    Affine2D::constant(Rational::ZERO)
                                } else {
                                    let mut matched = None;
                                    for (t_lo, t_hi, rate, base_tax, tname) in &tier_starts {
                                        let in_tier = match t_hi {
                                            Some(cap) => u_val > *t_lo && u_val <= *cap,
                                            None => u_val > *t_lo,
                                        };
                                        if in_tier {
                                            matched =
                                                Some((*t_lo, *rate, *base_tax, tname.clone()));
                                            break;
                                        }
                                    }
                                    if let Some((t_lo, rate, base_tax, tname)) = matched {
                                        if let Some(lbl) = label {
                                            branches.insert(format!("{}:{}", lbl, tname));
                                        }
                                        let excess = aff.checked_sub(Affine2D::constant(t_lo))?;
                                        excess
                                            .checked_scale(rate)?
                                            .checked_add(Affine2D::constant(base_tax))?
                                    } else {
                                        if let Some(lbl) = label {
                                            branches.insert(format!("{}:capped", lbl));
                                        }
                                        Affine2D::constant(accum_tax)
                                    }
                                };
                                out.push(PolyCell {
                                    polygon: p,
                                    value: CellVal::with_provenance(
                                        Outcome::Determined(res_aff),
                                        branches,
                                        cell.value.citations.clone(),
                                    ),
                                });
                            }
                        }
                        other => out.push(PolyCell {
                            polygon: cell.polygon,
                            value: CellVal::with_provenance(
                                other.clone(),
                                cell.value.branches,
                                cell.value.citations,
                            ),
                        }),
                    }
                }
                Ok(num2d_to_val(out))
            }
            Expr::LinearPhaseout {
                label,
                base,
                metric,
                start,
                end,
            } => {
                let b = val2d_as_num(&self.eval_expr(base)?)?;
                let m = val2d_as_num(&self.eval_expr(metric)?)?;
                let width = end.checked_sub(*start)?;
                let inv_w = Rational::ONE.checked_div(width)?;
                Ok(num2d_to_val(combine_2d(
                    &b,
                    &m,
                    self.max_cells,
                    |poly, vb, vm| {
                        let (base_branches, citations) = merge_meta(vb, vm);
                        match (&vb.outcome, &vm.outcome) {
                            (Outcome::Determined(f_base), Outcome::Determined(f_metric)) => {
                                let mut pieces = vec![poly];
                                if !f_metric.is_constant() {
                                    for thresh in [*start, *end] {
                                        let c_line = f_metric.c.checked_sub(thresh)?;
                                        let mut next = Vec::new();
                                        for p in pieces {
                                            let (pos, neg) =
                                                p.split_by_line(f_metric.ax, f_metric.ay, c_line)?;
                                            if let Some(pp) = pos {
                                                next.push(pp);
                                            }
                                            if let Some(np) = neg {
                                                next.push(np);
                                            }
                                        }
                                        pieces = next;
                                    }
                                }
                                let mut cells = Vec::with_capacity(pieces.len());
                                for p in pieces {
                                    let mid = p.interior_witness()?;
                                    let mv = f_metric.eval(mid)?;
                                    let mut branches = base_branches.clone();
                                    let aff = if mv <= *start {
                                        if let Some(lbl) = label {
                                            branches.insert(format!("{}:full", lbl));
                                        }
                                        *f_base
                                    } else if mv >= *end {
                                        if let Some(lbl) = label {
                                            branches.insert(format!("{}:exhausted", lbl));
                                        }
                                        Affine2D::constant(Rational::ZERO)
                                    } else {
                                        if let Some(lbl) = label {
                                            branches.insert(format!("{}:phaseout", lbl));
                                        }
                                        let rem =
                                            Affine2D::constant(*end).checked_sub(*f_metric)?;
                                        let frac = rem.checked_scale(inv_w)?;
                                        f_base.checked_mul_affine(frac)?
                                    };
                                    cells.push(PolyCell {
                                        polygon: p,
                                        value: CellVal::with_provenance(
                                            Outcome::Determined(aff),
                                            branches,
                                            citations.clone(),
                                        ),
                                    });
                                }
                                Ok(cells)
                            }
                            _ => {
                                let outcome = Outcome::combine(
                                    vb.outcome.clone(),
                                    vm.outcome.clone(),
                                    |x, _| Ok::<Affine2D, CoreError>(x),
                                )?;
                                Ok(vec![PolyCell {
                                    polygon: poly,
                                    value: CellVal::with_provenance(
                                        outcome,
                                        base_branches,
                                        citations,
                                    ),
                                }])
                            }
                        }
                    },
                )?))
            }
            Expr::Unresolved(m) => Ok(self.const_val(CellVal::new(Outcome::Unresolved(m.clone())))),
            Expr::OutsideScope(b) => {
                Ok(self.const_val(CellVal::new(Outcome::OutsideScope(b.clone()))))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegimeOutput2D {
    pub formula: Outcome<CellFormula2D>,
    pub at_witness: Outcome<ScalarValue>,
    pub slope_x: Option<Rational>,
    pub slope_y: Option<Rational>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Regime2D {
    pub index: usize,
    pub polygon: Polygon,
    pub area: Rational,
    pub area_fraction: Rational,
    pub witness: Point2D,
    pub outputs: BTreeMap<String, RegimeOutput2D>,
    pub active_branches: BTreeSet<String>,
    pub citations: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adjacency2D {
    pub left_regime: usize,
    pub right_regime: usize,
    /// The shared segment, from its first point to its second. `left_regime` lies to the left of
    /// that direction and `right_regime` to its right.
    pub edge: (Point2D, Point2D),
    pub kind: BoundaryKind,
    pub value_jumps: BTreeMap<String, Rational>,
    pub slope_x_jumps: BTreeMap<String, Rational>,
    pub slope_y_jumps: BTreeMap<String, Rational>,
    pub label_flips: BTreeMap<String, (String, String)>,
    pub tag_flips: BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>,
    pub activated_branches: BTreeSet<String>,
    pub deactivated_branches: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas2D {
    pub graph_id: String,
    pub axis_x: String,
    pub x_lo: Rational,
    pub x_hi: Rational,
    pub axis_y: String,
    pub y_lo: Rational,
    pub y_hi: Rational,
    pub total_area: Rational,
    pub circumstances: BTreeMap<String, String>,
    pub set_circumstances: BTreeMap<String, BTreeSet<String>>,
    pub missing_circumstances: BTreeSet<String>,
    pub fixed_params: BTreeMap<String, Option<Rational>>,
    pub defaulted: BTreeSet<String>,
    pub regimes: Vec<Regime2D>,
    pub adjacencies: Vec<Adjacency2D>,
}

/// Exact 2D convex-polygon discretization across `[x_lo, x_hi] x [y_lo, y_hi]`.
#[allow(clippy::too_many_arguments)]
fn eval_2d_graph_nodes(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    state: &StateInput,
    max_cells: usize,
) -> Result<
    (
        Polygon,
        crate::engine::ResolvedInputs,
        BTreeMap<String, Pwa2DVal>,
    ),
    CoreError,
> {
    if axis_x == axis_y {
        return Err(CoreError::InvalidInput(format!(
            "2D sweep requires two distinct axes, got '{}' twice",
            axis_x
        )));
    }
    if graph.param_def(axis_x).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "axis-x '{}' is not a declared parameter of '{}'",
            axis_x, graph.id
        )));
    }
    if graph.param_def(axis_y).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "axis-y '{}' is not a declared parameter of '{}'",
            axis_y, graph.id
        )));
    }
    let domain = Polygon::rect(x_lo, x_hi, y_lo, y_hi)?;
    let resolved = state.resolve_inputs(graph, &[axis_x, axis_y])?;

    let mut ctx = Eval2DCtx {
        axis_x,
        axis_y,
        domain: domain.clone(),
        max_cells,
        circumstances: &resolved.circumstances,
        set_circumstances: &resolved.set_circumstances,
        fixed_params: &resolved.params,
        node_values: BTreeMap::new(),
    };

    for node in &graph.nodes {
        let mut cells = ctx.eval_expr(&node.expr)?;
        if !node.citations.is_empty() {
            for c in &mut cells {
                c.value.citations.extend(node.citations.iter().cloned());
            }
        }
        ctx.node_values.insert(node.id.clone(), cells);
    }

    let node_values = ctx.node_values;
    Ok((domain, resolved, node_values))
}

/// Lightweight 2D discretization returning only `(polygon, outcome)` for a single output node.
/// Evaluates all graph nodes identically to [`discretize_2d`] (preserving non-affine and budget
/// refusals), while skipping witness/area/provenance/adjacency construction needed only for full
/// `Atlas2D` reports.
#[allow(clippy::too_many_arguments)]
pub(crate) fn discretize_2d_output_cells(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    state: &StateInput,
    output: &str,
    max_cells: usize,
) -> Result<Vec<(Polygon, Outcome<CellFormula2D>)>, CoreError> {
    if graph.node_def(output).is_none() {
        return Err(CoreError::InvalidInput(format!(
            "requested output node '{}' does not exist in graph '{}'",
            output, graph.id
        )));
    }
    let (_domain, _resolved, mut node_values) = eval_2d_graph_nodes(
        graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, state, max_cells,
    )?;
    let cells = node_values.remove(output).ok_or_else(|| {
        CoreError::Internal(format!(
            "output node '{}' missing after evaluating graph '{}'",
            output, graph.id
        ))
    })?;
    check_limit(cells.len(), max_cells)?;
    Ok(cells
        .into_iter()
        .map(|c| (c.polygon, c.value.outcome))
        .collect())
}

#[allow(clippy::too_many_arguments)]
pub fn discretize_2d(
    graph: &FormulaGraph,
    axis_x: &str,
    x_lo: Rational,
    x_hi: Rational,
    axis_y: &str,
    y_lo: Rational,
    y_hi: Rational,
    state: &StateInput,
    requested_outputs: &[String],
    max_cells: usize,
) -> Result<Atlas2D, CoreError> {
    let output_ids = select_outputs(graph, requested_outputs)?;
    let (domain, resolved, node_values) = eval_2d_graph_nodes(
        graph, axis_x, x_lo, x_hi, axis_y, y_lo, y_hi, state, max_cells,
    )?;
    let total_area = domain.area()?;

    // Jointly refine all requested outputs by intersecting their convex cell partitions.
    let mut joint: Vec<(Polygon, BTreeMap<String, CellVal<CellFormula2D>>)> =
        vec![(domain, BTreeMap::new())];
    for oid in &output_ids {
        let out_cells = node_values.get(oid).ok_or_else(|| {
            CoreError::Internal(format!(
                "output node '{}' missing after evaluating graph '{}'",
                oid, graph.id
            ))
        })?;
        let mut next = Vec::new();
        for (poly, map) in &joint {
            for oc in out_cells {
                if let Some(inter) = poly.intersect(&oc.polygon)? {
                    let mut m = map.clone();
                    m.insert(oid.clone(), oc.value.clone());
                    next.push((inter, m));
                    check_limit(next.len(), max_cells)?;
                }
            }
        }
        joint = next;
    }

    // Deterministic ordering by interior witness (x, y).
    let mut with_witness = Vec::with_capacity(joint.len());
    for (poly, map) in joint {
        let w = poly.interior_witness()?;
        with_witness.push((w, poly, map));
    }
    with_witness.sort_by_key(|(w, _, _)| *w);

    let mut regimes = Vec::with_capacity(with_witness.len());
    for (idx, (witness, polygon, map)) in with_witness.into_iter().enumerate() {
        let area = polygon.area()?;
        let area_fraction = area.checked_div(total_area)?;
        let mut outputs = BTreeMap::new();
        let mut active_branches = BTreeSet::new();
        let mut citations = BTreeSet::new();
        for (oid, cell) in map {
            active_branches.extend(cell.branches);
            citations.extend(cell.citations);
            let at_witness = cell.outcome.clone().try_map(|f| f.eval_at(witness))?;
            let (slope_x, slope_y) = match &cell.outcome {
                Outcome::Determined(CellFormula2D::Num(aff)) => (Some(aff.ax), Some(aff.ay)),
                _ => (None, None),
            };
            outputs.insert(
                oid,
                RegimeOutput2D {
                    formula: cell.outcome,
                    at_witness,
                    slope_x,
                    slope_y,
                },
            );
        }
        regimes.push(Regime2D {
            index: idx,
            polygon,
            area,
            area_fraction,
            witness,
            outputs,
            active_branches,
            citations,
        });
    }

    // Build exact shared-edge adjacency graph across regimes.
    let mut adjacencies = Vec::new();
    for i in 0..regimes.len() {
        for j in (i + 1)..regimes.len() {
            if let Some((e1, e2)) = shared_edge(&regimes[i].polygon, &regimes[j].polygon)? {
                let left = &regimes[i];
                let right = &regimes[j];
                let mid = Point2D {
                    x: e1.x.checked_add(e2.x)?.checked_div(Rational::from_int(2))?,
                    y: e1.y.checked_add(e2.y)?.checked_div(Rational::from_int(2))?,
                };
                let mut status_changed = false;
                let mut has_cliff = false;
                let mut has_label_flip = false;
                let mut has_kink = false;
                let mut value_jumps = BTreeMap::new();
                let mut slope_x_jumps = BTreeMap::new();
                let mut slope_y_jumps = BTreeMap::new();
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
                            Outcome::Determined(CellFormula2D::Num(lf)),
                            Outcome::Determined(CellFormula2D::Num(rf)),
                        ) => {
                            let vj = rf.eval(mid)?.checked_sub(lf.eval(mid)?)?;
                            let sxj = rf.ax.checked_sub(lf.ax)?;
                            let syj = rf.ay.checked_sub(lf.ay)?;
                            if !vj.is_zero() {
                                has_cliff = true;
                                value_jumps.insert(oid.clone(), vj);
                            }
                            if !sxj.is_zero() {
                                has_kink = true;
                                slope_x_jumps.insert(oid.clone(), sxj);
                            }
                            if !syj.is_zero() {
                                has_kink = true;
                                slope_y_jumps.insert(oid.clone(), syj);
                            }
                        }
                        (
                            Outcome::Determined(CellFormula2D::Sym(ls)),
                            Outcome::Determined(CellFormula2D::Sym(rs)),
                        ) => {
                            if ls != rs {
                                has_label_flip = true;
                                label_flips.insert(oid.clone(), (ls.clone(), rs.clone()));
                            }
                        }
                        (
                            Outcome::Determined(CellFormula2D::Set(lset)),
                            Outcome::Determined(CellFormula2D::Set(rset)),
                        ) if lset != rset => {
                            has_label_flip = true;
                            let added: BTreeSet<String> = rset.difference(lset).cloned().collect();
                            let removed: BTreeSet<String> =
                                lset.difference(rset).cloned().collect();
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

                // Skip purely internal polygon triangulation edges where nothing changes.
                if !status_changed
                    && !has_cliff
                    && !has_label_flip
                    && !has_kink
                    && activated_branches.is_empty()
                    && deactivated_branches.is_empty()
                {
                    continue;
                }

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

                adjacencies.push(Adjacency2D {
                    left_regime: i,
                    right_regime: j,
                    edge: (e1, e2),
                    kind,
                    value_jumps,
                    slope_x_jumps,
                    slope_y_jumps,
                    label_flips,
                    tag_flips,
                    activated_branches,
                    deactivated_branches,
                });
            }
        }
    }

    let (circumstances, set_circumstances, missing_circumstances) = resolved.split_circumstances();
    Ok(Atlas2D {
        graph_id: graph.id.clone(),
        axis_x: axis_x.to_string(),
        x_lo,
        x_hi,
        axis_y: axis_y.to_string(),
        y_lo,
        y_hi,
        total_area,
        circumstances,
        set_circumstances,
        missing_circumstances,
        fixed_params: resolved.params,
        defaulted: resolved.defaulted,
        regimes,
        adjacencies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(xn: i128, xd: i128, yn: i128, yd: i128) -> Point2D {
        Point2D {
            x: Rational::new(xn, xd).unwrap(),
            y: Rational::new(yn, yd).unwrap(),
        }
    }

    #[test]
    fn high_degree_polygon_wide_area_and_rotation_invariant_interior_witness() {
        // Purely synthetic convex 14-gon bounded by parabolic tangents with prime slope steps.
        // Its full-vertex centroid, its exact area, and its area/10000 share all leave i128.
        let verts = vec![
            pt(1_499_887, 30_038, 68_900, 15_019),
            pt(3_508_696, 63_725, 45_700, 2_549),
            pt(2_967_341, 50_860, 78_100, 2_543),
            pt(15_230_001, 253_900, 110_100, 2_539),
            pt(7_595_427, 126_550, 141_900, 2_531),
            pt(7_368_819, 126_050, 173_100, 2_521),
            pt(3_461_746, 62_575, 203_300, 2_503),
            pt(18_407_926, 368_575, 1_408_900, 14_743),
            pt(2_713_559, 61_175, 196_100, 2_447),
            pt(505_508, 12_205, 165_700, 2_441),
            pt(487_177, 12_185, 135_700, 2_437),
            pt(2_424_907, 60_575, 105_500, 2_423),
            pt(10_043_077, 241_700, 75_900, 2_417),
            pt(10_732_121, 241_100, 46_700, 2_411),
        ];
        let poly = Polygon::from_ccw_vertices(verts.clone())
            .unwrap()
            .expect("non-degenerate synthetic 14-gon");
        assert_eq!(poly.vertices.len(), 14);

        // Full-vertex centroid, exact area, and area/10000 all overflow i128 on this 14-gon.
        assert!(matches!(
            poly.centroid(),
            Err(CoreError::Rational(RationalError::Overflow))
        ));
        assert!(matches!(
            poly.area(),
            Err(CoreError::Rational(RationalError::Overflow))
        ));
        let wide_area = poly.wide_area().unwrap();
        assert!(wide_area.is_positive());
        assert_eq!(wide_area.to_rational(), None);
        let share = wide_area.checked_div(Rational::from_int(10_000)).unwrap();
        assert_eq!(share.to_rational(), None);

        // interior_witness succeeds, lies strictly inside every edge, and is invariant to rotation.
        let witness = poly.interior_witness().unwrap();
        assert!(poly.contains(witness).unwrap());
        let n = poly.vertices.len();
        for i in 0..n {
            let a = poly.vertices[i];
            let b = poly.vertices[(i + 1) % n];
            let cross =
                b.x.checked_sub(a.x)
                    .unwrap()
                    .checked_mul(witness.y.checked_sub(a.y).unwrap())
                    .unwrap()
                    .checked_sub(
                        b.y.checked_sub(a.y)
                            .unwrap()
                            .checked_mul(witness.x.checked_sub(a.x).unwrap())
                            .unwrap(),
                    )
                    .unwrap();
            assert!(
                cross.is_positive(),
                "witness must lie strictly inside edge {}",
                i
            );
        }
        for shift in 1..n {
            let mut rotated = verts.clone();
            rotated.rotate_left(shift);
            let alt = Polygon::from_ccw_vertices(rotated).unwrap().unwrap();
            assert_eq!(alt.interior_witness().unwrap(), witness);
        }

        // Adding a.x*b.y and -(b.x*a.y) separately into WideSum avoids checked_sub overflow
        // when both products fit i128 near i128::MAX.
        let p = 10_000_000_000_000_000_003i128;
        let q = 10_000_000_000_000_000_009i128;
        let rect = Polygon::rect(
            Rational::new(-p + 1, p).unwrap(),
            Rational::new(p + 1, p).unwrap(),
            Rational::ZERO,
            Rational::new(q + 1, q).unwrap(),
        )
        .unwrap();
        assert_eq!(rect.area().unwrap(), Rational::new(2 * (q + 1), q).unwrap());
    }
}
