//! Exact normalized box margin and exact optimal-set intersections (M8.1 & M8.2).
//!
//! For a 1D interval `I` inside `[lo, hi]`, the normalized box margin is `width / (2 * (hi - lo))`
//! (or `0` when `lo == hi`), uniquely attained at the midpoint of `I`.
//!
//! For a 2D region `R` (one convex cell or a union of convex cells joined across phantom edges)
//! inside `[x_lo, x_hi] x [y_lo, y_hi]` with spans `S_x = x_hi - x_lo` and `S_y = y_hi - y_lo`,
//! the normalized box margin `m(p, R)` of a point `p = (x, y)` in `R` is the largest `m >= 0`
//! such that the closed box `[x - m * S_x, x + m * S_x] x [y - m * S_y, y + m * S_y]` fits inside
//! the closure of `R`. Under normalization `u = (x - x_lo) / S_x`, `v = (y - y_lo) / S_y`, this is
//! the largest axis-aligned square `[u - m, u + m] x [v - m, v + m]` inside `R_norm`.
//!
//! Every distance, linear program, optimal ridge centroid, and polygon intersection runs in exact
//! rational arithmetic (`WideRational` internally so intermediate 3x3 determinants cannot overflow
//! `i128`) with zero floats and zero square roots.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use graphula_ir::{Rational, RationalError, WideRational, WideSum};

use crate::poly2d::{Point2D, Polygon};
use crate::pwa::{CoreError, Interval};

// --- 1D Margin & Interval Set Intersection ---

/// Exact normalized half-width margin `width / (2 * (hi - lo))` of a 1D interval inside
/// `[lo, hi]`, or `0` for point intervals and degenerate spans (`lo == hi`).
pub fn interval_margin(
    interval: Interval,
    lo: Rational,
    hi: Rational,
) -> Result<Rational, CoreError> {
    let span = hi.checked_sub(lo)?;
    if !span.is_positive() {
        return Ok(Rational::ZERO);
    }
    let width = interval.hi.checked_sub(interval.lo)?;
    if !width.is_positive() {
        return Ok(Rational::ZERO);
    }
    let w = WideRational::from_rational(width);
    let denom = WideRational::from_rational(span).times(2);
    w.checked_div_wide(&denom)?
        .to_rational()
        .ok_or(CoreError::Rational(RationalError::Overflow))
}

/// Exact intersection of two single 1D intervals, preserving open/closed endpoints and point
/// intersections `[t, t]`.
pub fn intersect_interval(a: Interval, b: Interval) -> Option<Interval> {
    let (lo, lo_inc) = match a.lo.cmp(&b.lo) {
        Ordering::Greater => (a.lo, a.lo_inc),
        Ordering::Less => (b.lo, b.lo_inc),
        Ordering::Equal => (a.lo, a.lo_inc && b.lo_inc),
    };
    let (hi, hi_inc) = match a.hi.cmp(&b.hi) {
        Ordering::Less => (a.hi, a.hi_inc),
        Ordering::Greater => (b.hi, b.hi_inc),
        Ordering::Equal => (a.hi, a.hi_inc && b.hi_inc),
    };
    if lo > hi || (lo == hi && !(lo_inc && hi_inc)) {
        return None;
    }
    Some(Interval {
        lo,
        lo_inc,
        hi,
        hi_inc,
    })
}

/// Exact intersection of two sorted lists of disjoint 1D intervals.
pub fn intersect_intervals(a: &[Interval], b: &[Interval]) -> Vec<Interval> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if let Some(iv) = intersect_interval(a[i], b[j]) {
            out.push(iv);
        }
        match a[i].hi.cmp(&b[j].hi) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                if !a[i].hi_inc && b[j].hi_inc {
                    i += 1;
                } else if a[i].hi_inc && !b[j].hi_inc {
                    j += 1;
                } else {
                    i += 1;
                    j += 1;
                }
            }
        }
    }
    out
}

/// Coalesces sorted or unsorted 1D intervals whenever two intervals overlap or touch with at least
/// one closed endpoint (`[a, p]` + `(p, b]` -> `[a, b]`), while preserving genuine open single-point
/// gaps (`[a, p)` + `(p, b]` stays two separate intervals).
pub fn coalesce_intervals(mut ivs: Vec<Interval>) -> Vec<Interval> {
    if ivs.len() <= 1 {
        return ivs;
    }
    ivs.sort_by(|a, b| a.lo.cmp(&b.lo).then_with(|| b.lo_inc.cmp(&a.lo_inc)));
    let mut out: Vec<Interval> = Vec::with_capacity(ivs.len());
    for iv in ivs {
        if let Some(last) = out.last_mut() {
            let touches_or_overlaps =
                iv.lo < last.hi || (iv.lo == last.hi && (last.hi_inc || iv.lo_inc));
            if touches_or_overlaps {
                if iv.hi > last.hi {
                    last.hi = iv.hi;
                    last.hi_inc = iv.hi_inc;
                } else if iv.hi == last.hi {
                    last.hi_inc = last.hi_inc || iv.hi_inc;
                }
                continue;
            }
        }
        out.push(iv);
    }
    out
}

/// Exact intersection of a non-empty family of sorted disjoint 1D interval sets.
pub fn intersect_interval_sets(sets: &[Vec<Interval>]) -> Vec<Interval> {
    let Some((first, rest)) = sets.split_first() else {
        return Vec::new();
    };
    let mut acc = coalesce_intervals(first.clone());
    for s in rest {
        let coalesced = coalesce_intervals(s.clone());
        acc = intersect_intervals(&acc, &coalesced);
        if acc.is_empty() {
            break;
        }
    }
    coalesce_intervals(acc)
}

// --- 2D Convex Polygon Intersection ---

/// Exact intersection of two CCW convex polygons via Sutherland-Hodgman half-space clipping in
/// `WideRational` arithmetic so intermediate half-plane coefficients cannot prematurely overflow
/// `i128` when the input and output vertices fit in `i128`. Returns `None` when the intersection
/// has zero area (empty, point, or shared edge).
pub fn poly_intersect(a: &Polygon, b: &Polygon) -> Result<Option<Polygon>, CoreError> {
    if !a.bbox_overlaps_strict(b) {
        return Ok(None);
    }
    let mut verts: Vec<WidePt> = a
        .vertices
        .iter()
        .map(|p| WidePt {
            u: WideRational::from_rational(p.x),
            v: WideRational::from_rational(p.y),
        })
        .collect();
    let n = b.vertices.len();
    for i in 0..n {
        let p = b.vertices[i];
        let q = b.vertices[(i + 1) % n];
        let px = WideRational::from_rational(p.x);
        let py = WideRational::from_rational(p.y);
        let qx = WideRational::from_rational(q.x);
        let qy = WideRational::from_rational(q.y);
        let dx = qx.sub(&px);
        let dy = qy.sub(&py);
        // Inward half-space (left of p -> q): (-dy)*x + dx*y + (dy*p.x - dx*p.y) >= 0.
        let ca = dy.neg();
        let cb = dx;
        let cc = dy.mul(&px).sub(&cb.mul(&py));
        verts = clip_wide_convex(verts, &ca, &cb, &cc);
        if verts.len() < 3 {
            return Ok(None);
        }
    }
    // Reject zero-area degenerate polygons using exact WideRational twice-area.
    let m = verts.len();
    let mut area2 = WideRational::zero();
    for i in 0..m {
        let p = &verts[i];
        let q = &verts[(i + 1) % m];
        area2 = area2.add(&p.u.mul(&q.v).sub(&q.u.mul(&p.v)));
    }
    if !area2.is_positive() {
        return Ok(None);
    }
    let mut pts = Vec::with_capacity(m);
    for pt in verts {
        let x =
            pt.u.to_rational()
                .ok_or(CoreError::Rational(RationalError::Overflow))?;
        let y =
            pt.v.to_rational()
                .ok_or(CoreError::Rational(RationalError::Overflow))?;
        pts.push(Point2D { x, y });
    }
    // `clip_wide_convex` already deduplicated vertices and stripped collinear points in
    // `WideRational`, and `area2 > 0` above guarantees a non-degenerate CCW convex polygon without
    // re-running `i128` cross products inside `Polygon::from_ccw_vertices`.
    Ok(Some(
        Polygon::from_verified_ccw_vertices(pts).starting_at_least_vertex(),
    ))
}

/// Exact intersection of a family of 2D convex-polygon unions. Returns non-degenerate convex
/// polygons in canonical least-vertex form, sorted by centroid witness.
pub fn intersect_polygon_sets(
    sets: &[Vec<Polygon>],
    max_cells: usize,
) -> Result<Vec<Polygon>, CoreError> {
    let Some((first, rest)) = sets.split_first() else {
        return Ok(Vec::new());
    };
    let mut acc: Vec<Polygon> = first
        .iter()
        .map(|p| p.clone().starting_at_least_vertex())
        .collect();
    for next_set in rest {
        let mut next_acc = Vec::new();
        for pa in &acc {
            for pb in next_set {
                if let Some(inter) = poly_intersect(pa, pb)? {
                    next_acc.push(inter);
                    if next_acc.len() > max_cells {
                        return Err(CoreError::CellLimitExceeded(max_cells));
                    }
                }
            }
        }
        acc = next_acc;
        if acc.is_empty() {
            break;
        }
    }
    let mut keyed: Vec<(Point2D, Polygon)> = Vec::with_capacity(acc.len());
    for poly in acc {
        let w = poly.interior_witness()?;
        keyed.push((w, poly));
    }
    keyed.sort_by_key(|(w, _)| *w);
    Ok(keyed.into_iter().map(|(_, p)| p).collect())
}

// --- Exact 2D Normalized Box Margin ---

/// Result of exact 2D max-margin calculation over a region (single cell or multi-cell union).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionMargin2D {
    pub witness: Point2D,
    pub margin: WideRational,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WidePt {
    u: WideRational,
    v: WideRational,
}

/// Linear constraint `a*u + b*v + e*m + d >= 0` over normalized `(u, v, m)`.
#[derive(Debug, Clone)]
struct Lin3 {
    a: WideRational,
    b: WideRational,
    e: WideRational,
    d: WideRational,
}

impl Lin3 {
    fn eval(&self, u: &WideRational, v: &WideRational, m: &WideRational) -> WideRational {
        self.a
            .mul(u)
            .add(&self.b.mul(v))
            .add(&self.e.mul(m))
            .add(&self.d)
    }
}

/// Linear constraint `p*x + q*y + r >= 0`.
#[derive(Debug, Clone)]
struct Lin2 {
    p: WideRational,
    q: WideRational,
    r: WideRational,
}

impl Lin2 {
    fn eval(&self, x: &WideRational, y: &WideRational) -> WideRational {
        self.p.mul(x).add(&self.q.mul(y)).add(&self.r)
    }
}

/// Linear constraint `alpha*t + beta >= 0`.
#[derive(Debug, Clone)]
struct Lin1 {
    alpha: WideRational,
    beta: WideRational,
}

fn wide_half() -> WideRational {
    WideRational::from_rational(Rational::new(1, 2).expect("1/2 valid"))
}

fn solve_lp1(
    constraints: &[Lin1],
    obj_t: &WideRational,
    t_lo: WideRational,
    t_hi: WideRational,
) -> Option<WideRational> {
    let mut lo = t_lo;
    let mut hi = t_hi;
    for c in constraints {
        if c.alpha.is_zero() {
            if c.beta.is_negative() {
                return None;
            }
            continue;
        }
        let bound = c
            .beta
            .neg()
            .checked_div_wide(&c.alpha)
            .expect("non-zero alpha");
        if c.alpha.is_positive() {
            if bound > lo {
                lo = bound;
            }
        } else if bound < hi {
            hi = bound;
        }
        if lo > hi {
            return None;
        }
    }
    if obj_t.is_positive() {
        Some(hi)
    } else if obj_t.is_negative() {
        Some(lo)
    } else {
        Some(lo.add(&hi).checked_div(Rational::from_int(2)).ok()?)
    }
}

/// Maximize `obj_x * x + obj_y * y` over `(x, y) in [0, x_hi] x [0, y_hi]` subject to
/// `constraints`. Exact incremental LP (Seidel's deterministic pass).
fn solve_lp2(
    constraints: &[Lin2],
    obj_x: &WideRational,
    obj_y: &WideRational,
    x_hi: WideRational,
    y_hi: WideRational,
) -> Option<(WideRational, WideRational)> {
    let zero = WideRational::zero();
    let one = WideRational::one();
    let neg_one = one.neg();

    let mut cur_x = if obj_x.is_negative() {
        zero.clone()
    } else {
        x_hi.clone()
    };
    let mut cur_y = if obj_y.is_negative() {
        zero.clone()
    } else {
        y_hi.clone()
    };

    let mut active: Vec<Lin2> = Vec::with_capacity(constraints.len() + 4);
    active.push(Lin2 {
        p: one.clone(),
        q: zero.clone(),
        r: zero.clone(),
    });
    active.push(Lin2 {
        p: neg_one.clone(),
        q: zero.clone(),
        r: x_hi.clone(),
    });
    active.push(Lin2 {
        p: zero.clone(),
        q: one.clone(),
        r: zero.clone(),
    });
    active.push(Lin2 {
        p: zero.clone(),
        q: neg_one,
        r: y_hi.clone(),
    });

    for c in constraints {
        if !c.eval(&cur_x, &cur_y).is_negative() {
            active.push(c.clone());
            continue;
        }
        // Optimum must lie on c.p * x + c.q * y + c.r == 0.
        if !c.p.is_zero() {
            // x = -(c.q * y + c.r) / c.p
            let slope = c.q.neg().checked_div_wide(&c.p).ok()?;
            let intercept = c.r.neg().checked_div_wide(&c.p).ok()?;
            let obj_t = obj_y.add(&obj_x.mul(&slope));
            let mut sub = Vec::with_capacity(active.len());
            for a in &active {
                sub.push(Lin1 {
                    alpha: a.q.add(&a.p.mul(&slope)),
                    beta: a.r.add(&a.p.mul(&intercept)),
                });
            }
            let y = solve_lp1(&sub, &obj_t, zero.clone(), y_hi.clone())?;
            let x = slope.mul(&y).add(&intercept);
            cur_x = x;
            cur_y = y;
        } else if !c.q.is_zero() {
            // y = -c.r / c.q
            let y_fixed = c.r.neg().checked_div_wide(&c.q).ok()?;
            if y_fixed.is_negative() || y_fixed > y_hi {
                return None;
            }
            let mut sub = Vec::with_capacity(active.len());
            for a in &active {
                sub.push(Lin1 {
                    alpha: a.p.clone(),
                    beta: a.r.add(&a.q.mul(&y_fixed)),
                });
            }
            let x = solve_lp1(&sub, obj_x, zero.clone(), x_hi.clone())?;
            cur_x = x;
            cur_y = y_fixed;
        } else {
            return None;
        }
        active.push(c.clone());
    }
    Some((cur_x, cur_y))
}

/// Maximize `m` over `(u, v, m) in [0, 1] x [0, 1] x [0, 1/2]` subject to `constraints`.
fn solve_lp3(constraints: &[Lin3]) -> Option<(WideRational, WideRational, WideRational)> {
    let zero = WideRational::zero();
    let one = WideRational::one();
    let neg_one = one.neg();
    let half = wide_half();

    let mut cur_u = half.clone();
    let mut cur_v = half.clone();
    let mut cur_m = half.clone();

    let mut active: Vec<Lin3> = Vec::with_capacity(constraints.len() + 6);
    active.push(Lin3 {
        a: one.clone(),
        b: zero.clone(),
        e: zero.clone(),
        d: zero.clone(),
    });
    active.push(Lin3 {
        a: neg_one.clone(),
        b: zero.clone(),
        e: zero.clone(),
        d: one.clone(),
    });
    active.push(Lin3 {
        a: zero.clone(),
        b: one.clone(),
        e: zero.clone(),
        d: zero.clone(),
    });
    active.push(Lin3 {
        a: zero.clone(),
        b: neg_one.clone(),
        e: zero.clone(),
        d: one.clone(),
    });
    active.push(Lin3 {
        a: zero.clone(),
        b: zero.clone(),
        e: one.clone(),
        d: zero.clone(),
    });
    active.push(Lin3 {
        a: zero.clone(),
        b: zero.clone(),
        e: neg_one,
        d: half.clone(),
    });

    for c in constraints {
        if !c.eval(&cur_u, &cur_v, &cur_m).is_negative() {
            active.push(c.clone());
            continue;
        }
        // Optimum must lie on c.a * u + c.b * v + c.e * m + c.d == 0.
        if !c.a.is_zero() {
            // u = -(c.b * v + c.e * m + c.d) / c.a
            let kv = c.b.neg().checked_div_wide(&c.a).ok()?;
            let km = c.e.neg().checked_div_wide(&c.a).ok()?;
            let kd = c.d.neg().checked_div_wide(&c.a).ok()?;
            let mut sub = Vec::with_capacity(active.len());
            for h in &active {
                sub.push(Lin2 {
                    p: h.b.add(&h.a.mul(&kv)),
                    q: h.e.add(&h.a.mul(&km)),
                    r: h.d.add(&h.a.mul(&kd)),
                });
            }
            let (v, m) = solve_lp2(&sub, &zero, &one, one.clone(), half.clone())?;
            let u = kv.mul(&v).add(&km.mul(&m)).add(&kd);
            cur_u = u;
            cur_v = v;
            cur_m = m;
        } else if !c.b.is_zero() {
            // v = -(c.e * m + c.d) / c.b
            let km = c.e.neg().checked_div_wide(&c.b).ok()?;
            let kd = c.d.neg().checked_div_wide(&c.b).ok()?;
            let mut sub = Vec::with_capacity(active.len());
            for h in &active {
                sub.push(Lin2 {
                    p: h.a.clone(),
                    q: h.e.add(&h.b.mul(&km)),
                    r: h.d.add(&h.b.mul(&kd)),
                });
            }
            let (u, m) = solve_lp2(&sub, &zero, &one, one.clone(), half.clone())?;
            let v = km.mul(&m).add(&kd);
            cur_u = u;
            cur_v = v;
            cur_m = m;
        } else if !c.e.is_zero() {
            // m = -c.d / c.e is fixed; solve 2D feasibility in (u, v).
            let m_fixed = c.d.neg().checked_div_wide(&c.e).ok()?;
            if m_fixed.is_negative() || m_fixed > half {
                return None;
            }
            let mut sub = Vec::with_capacity(active.len());
            for h in &active {
                sub.push(Lin2 {
                    p: h.a.clone(),
                    q: h.b.clone(),
                    r: h.d.add(&h.e.mul(&m_fixed)),
                });
            }
            let (u, v) = solve_lp2(&sub, &zero, &zero, one.clone(), one.clone())?;
            cur_u = u;
            cur_v = v;
            cur_m = m_fixed;
        } else {
            return None;
        }
        active.push(c.clone());
    }
    Some((cur_u, cur_v, cur_m))
}

/// Clips a convex vertex list (which may be a 2D polygon, a 1D segment of 2 points, or a single
/// point) against the half-plane `a*u + b*v + c >= 0`, preserving degenerate 0D/1D optimal ridges.
fn clip_wide_convex(
    verts: Vec<WidePt>,
    a: &WideRational,
    b: &WideRational,
    c: &WideRational,
) -> Vec<WidePt> {
    let eval = |pt: &WidePt| a.mul(&pt.u).add(&b.mul(&pt.v)).add(c);
    if verts.is_empty() {
        return verts;
    }
    if verts.len() == 1 {
        return if !eval(&verts[0]).is_negative() {
            verts
        } else {
            Vec::new()
        };
    }
    if verts.len() == 2 {
        let p = &verts[0];
        let q = &verts[1];
        let vp = eval(p);
        let vq = eval(q);
        let p_in = !vp.is_negative();
        let q_in = !vq.is_negative();
        if p_in && q_in {
            return verts;
        }
        if !p_in && !q_in {
            return Vec::new();
        }
        let denom = vp.sub(&vq);
        let t = vp.checked_div_wide(&denom).expect("opposite signs");
        let inter = WidePt {
            u: p.u.add(&t.mul(&q.u.sub(&p.u))),
            v: p.v.add(&t.mul(&q.v.sub(&p.v))),
        };
        let mut res = Vec::with_capacity(2);
        if p_in {
            res.push(p.clone());
        }
        if res.last() != Some(&inter) {
            res.push(inter);
        }
        if q_in && res.last() != Some(q) {
            res.push(q.clone());
        }
        return res;
    }

    let n = verts.len();
    let vals: Vec<WideRational> = verts.iter().map(eval).collect();
    if vals.iter().all(|v| !v.is_negative()) {
        return verts;
    }
    if vals.iter().all(|v| v.is_negative()) {
        return Vec::new();
    }

    let mut raw = Vec::with_capacity(n + 1);
    for i in 0..n {
        let j = (i + 1) % n;
        let p = &verts[i];
        let q = &verts[j];
        let vp = &vals[i];
        let vq = &vals[j];
        let p_in = !vp.is_negative();
        let q_in = !vq.is_negative();
        if p_in {
            raw.push(p.clone());
        }
        if p_in != q_in {
            let denom = vp.sub(vq);
            let t = vp.checked_div_wide(&denom).expect("opposite signs");
            let inter = WidePt {
                u: p.u.add(&t.mul(&q.u.sub(&p.u))),
                v: p.v.add(&t.mul(&q.v.sub(&p.v))),
            };
            raw.push(inter);
        }
    }

    // Deduplicate consecutive identical points (and wrap-around).
    let mut dedup: Vec<WidePt> = Vec::with_capacity(raw.len());
    for pt in raw {
        if dedup.last() != Some(&pt) {
            dedup.push(pt);
        }
    }
    if dedup.len() > 1 && dedup.first() == dedup.last() {
        dedup.pop();
    }
    if dedup.len() <= 2 {
        return dedup;
    }
    // Remove collinear interior vertices while keeping endpoints if the polygon collapsed to a line.
    let m = dedup.len();
    let mut non_collinear = Vec::with_capacity(m);
    for i in 0..m {
        let prev = &dedup[(i + m - 1) % m];
        let curr = &dedup[i];
        let next = &dedup[(i + 1) % m];
        let dx1 = curr.u.sub(&prev.u);
        let dy1 = curr.v.sub(&prev.v);
        let dx2 = next.u.sub(&curr.u);
        let dy2 = next.v.sub(&curr.v);
        let cross = dx1.mul(&dy2).sub(&dy1.mul(&dx2));
        if !cross.is_zero() {
            non_collinear.push(curr.clone());
        }
    }
    if non_collinear.len() >= 3 {
        return non_collinear;
    }
    // Collapsed to a 1D segment: keep the two extreme endpoints lexicographically.
    let mut min_pt = dedup[0].clone();
    let mut max_pt = dedup[0].clone();
    for pt in &dedup[1..] {
        if (&pt.u, &pt.v) < (&min_pt.u, &min_pt.v) {
            min_pt = pt.clone();
        }
        if (&pt.u, &pt.v) > (&max_pt.u, &max_pt.v) {
            max_pt = pt.clone();
        }
    }
    if min_pt == max_pt {
        vec![min_pt]
    } else {
        vec![min_pt, max_pt]
    }
}

/// Computes the exact canonical witness at the optimal margin `m_opt` by intersecting all LP
/// constraints at `m = m_opt` inside `[0, 1]^2` and taking the vertex centroid of the optimal
/// locus (point, segment midpoint, or 2D face centroid).
fn canonical_witness_at_margin(
    constraints: &[Lin3],
    m_opt: &WideRational,
    fallback: (WideRational, WideRational),
) -> (WideRational, WideRational) {
    let zero = WideRational::zero();
    let one = WideRational::one();
    let mut locus = vec![
        WidePt {
            u: zero.clone(),
            v: zero.clone(),
        },
        WidePt {
            u: one.clone(),
            v: zero.clone(),
        },
        WidePt {
            u: one.clone(),
            v: one.clone(),
        },
        WidePt { u: zero, v: one },
    ];
    for c in constraints {
        let rhs = c.e.mul(m_opt).add(&c.d);
        locus = clip_wide_convex(locus, &c.a, &c.b, &rhs);
        if locus.is_empty() {
            return fallback;
        }
    }
    let count = Rational::from_int(locus.len() as i128);
    let mut su = WideSum::new();
    let mut sv = WideSum::new();
    for pt in &locus {
        su.add_wide(&pt.u);
        sv.add_wide(&pt.v);
    }
    let u = su.total().checked_div(count).unwrap_or(fallback.0);
    let v = sv.total().checked_div(count).unwrap_or(fallback.1);
    (u, v)
}

/// Normalized oriented boundary segment `p1 -> p2` of a region `R`, with interior of `R` on its
/// left (`a*u + b*v + c >= 0` is the inward side, normalized so `|a| + |b| == 1`).
#[derive(Debug, Clone)]
struct NormEdge {
    u_min: WideRational,
    u_max: WideRational,
    v_min: WideRational,
    v_max: WideRational,
    /// Inward normal scaled by `1 / (|a_raw| + |b_raw|)` so `a*u + b*v + c` equals signed L-inf
    /// distance to the supporting line (`> 0` on the inward side).
    a: WideRational,
    b: WideRational,
    c: WideRational,
}

impl NormEdge {
    fn from_points(p1: &WidePt, p2: &WidePt) -> Option<Self> {
        let du = p2.u.sub(&p1.u);
        let dv = p2.v.sub(&p1.v);
        if du.is_zero() && dv.is_zero() {
            return None;
        }
        let a_raw = dv.neg();
        let b_raw = du;
        let c_raw = dv.mul(&p1.u).sub(&b_raw.mul(&p1.v));
        let l1 = a_raw.abs().add(&b_raw.abs());
        let a = a_raw.checked_div_wide(&l1).ok()?;
        let b = b_raw.checked_div_wide(&l1).ok()?;
        let c = c_raw.checked_div_wide(&l1).ok()?;
        let (u_min, u_max) = if p1.u <= p2.u {
            (p1.u.clone(), p2.u.clone())
        } else {
            (p2.u.clone(), p1.u.clone())
        };
        let (v_min, v_max) = if p1.v <= p2.v {
            (p1.v.clone(), p2.v.clone())
        } else {
            (p2.v.clone(), p1.v.clone())
        };
        Some(NormEdge {
            u_min,
            u_max,
            v_min,
            v_max,
            a,
            b,
            c,
        })
    }

    /// Exact L-inf distance from `(u, v)` to this closed segment by the 2D Separating Axis Theorem:
    /// `max(0, u_min - u, u - u_max, v_min - v, v - v_max, |a*u + b*v + c|)`.
    fn l_inf_dist(&self, u: &WideRational, v: &WideRational) -> WideRational {
        let mut best = WideRational::zero();
        let candidates = [
            self.u_min.sub(u),
            u.sub(&self.u_max),
            self.v_min.sub(v),
            v.sub(&self.v_max),
            self.a.mul(u).add(&self.b.mul(v)).add(&self.c).abs(),
        ];
        for cand in candidates {
            if cand > best {
                best = cand;
            }
        }
        best
    }

    /// Linear pieces `f_t(u, v) >= m` whose disjunction `OR_t (f_t(u, v) >= m)` is exact for
    /// `l_inf_dist(u, v) >= m` (for `m >= 0`).
    fn disjunctive_pieces(&self) -> Vec<Lin3> {
        let zero = WideRational::zero();
        let one = WideRational::one();
        let neg_one = one.neg();
        let mut pieces = Vec::with_capacity(6);
        // 1. Inward line distance: a*u + b*v - m + c >= 0
        pieces.push(Lin3 {
            a: self.a.clone(),
            b: self.b.clone(),
            e: neg_one.clone(),
            d: self.c.clone(),
        });
        // 2. Outward line distance: -a*u - b*v - m - c >= 0
        pieces.push(Lin3 {
            a: self.a.neg(),
            b: self.b.neg(),
            e: neg_one.clone(),
            d: self.c.neg(),
        });
        // 3. Left of segment bbox: -u - m + u_min >= 0 (skipped if u_min == 0 since u >= 0)
        if self.u_min.is_positive() {
            pieces.push(Lin3 {
                a: neg_one.clone(),
                b: zero.clone(),
                e: neg_one.clone(),
                d: self.u_min.clone(),
            });
        }
        // 4. Right of segment bbox: u - m - u_max >= 0 (skipped if u_max >= 1)
        if self.u_max < one {
            pieces.push(Lin3 {
                a: one.clone(),
                b: zero.clone(),
                e: neg_one.clone(),
                d: self.u_max.neg(),
            });
        }
        // 5. Below segment bbox: -v - m + v_min >= 0
        if self.v_min.is_positive() {
            pieces.push(Lin3 {
                a: zero.clone(),
                b: neg_one.clone(),
                e: neg_one.clone(),
                d: self.v_min.clone(),
            });
        }
        // 6. Above segment bbox: v - m - v_max >= 0
        if self.v_max < one {
            pieces.push(Lin3 {
                a: zero,
                b: one,
                e: neg_one,
                d: self.v_max.neg(),
            });
        }
        pieces
    }
}

fn norm_point(
    pt: Point2D,
    x_lo: &WideRational,
    sx: &WideRational,
    y_lo: &WideRational,
    sy: &WideRational,
) -> Result<WidePt, CoreError> {
    let u = WideRational::from_rational(pt.x)
        .sub(x_lo)
        .checked_div_wide(sx)?;
    let v = WideRational::from_rational(pt.y)
        .sub(y_lo)
        .checked_div_wide(sy)?;
    Ok(WidePt { u, v })
}

fn denorm_point(
    u: &WideRational,
    v: &WideRational,
    x_lo: &WideRational,
    sx: &WideRational,
    y_lo: &WideRational,
    sy: &WideRational,
) -> Result<Point2D, CoreError> {
    let x = x_lo
        .add(&u.mul(sx))
        .to_rational()
        .ok_or(CoreError::Rational(RationalError::Overflow))?;
    let y = y_lo
        .add(&v.mul(sy))
        .to_rational()
        .ok_or(CoreError::Rational(RationalError::Overflow))?;
    Ok(Point2D { x, y })
}

/// Subtract union of sorted disjoint closed 1D intervals `cut` from sorted disjoint `base`,
/// coalescing touching segments `[a, b]` and `[b, c]` into `[a, c]`.
fn subtract_closed_1d(
    base: &[(WideRational, WideRational)],
    cut: &[(WideRational, WideRational)],
) -> Vec<(WideRational, WideRational)> {
    let mut merged_base = merge_closed_1d(base);
    let merged_cut = merge_closed_1d(cut);
    for (c_lo, c_hi) in merged_cut {
        let mut next = Vec::with_capacity(merged_base.len() + 1);
        for (b_lo, b_hi) in merged_base {
            if c_hi <= b_lo || c_lo >= b_hi {
                next.push((b_lo, b_hi));
            } else {
                if b_lo < c_lo {
                    next.push((b_lo, c_lo.clone()));
                }
                if c_hi < b_hi {
                    next.push((c_hi.clone(), b_hi));
                }
            }
        }
        merged_base = next;
        if merged_base.is_empty() {
            break;
        }
    }
    merged_base
}

fn merge_closed_1d(segs: &[(WideRational, WideRational)]) -> Vec<(WideRational, WideRational)> {
    if segs.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<(WideRational, WideRational)> =
        segs.iter().filter(|(lo, hi)| lo < hi).cloned().collect();
    sorted.sort();
    let mut out: Vec<(WideRational, WideRational)> = Vec::with_capacity(sorted.len());
    for (lo, hi) in sorted {
        if let Some(last) = out.last_mut() {
            if lo <= last.1 {
                if hi > last.1 {
                    last.1 = hi;
                }
                continue;
            }
        }
        out.push((lo, hi));
    }
    out
}

/// Extracts the exact minimal oriented boundary edges of any union of CCW convex polygons
/// (supporting line arrangements, T-junctions, holes, and disconnected consensus islands) by
/// canceling opposite collinear intervals along every supporting line, and returns `(edges,
/// is_convex)`.
fn extract_region_boundary_edges(
    cells: &[Polygon],
    x_lo: &WideRational,
    sx: &WideRational,
    y_lo: &WideRational,
    sy: &WideRational,
) -> Result<(Vec<NormEdge>, bool), CoreError> {
    // Fast path for a single convex cell: already minimal CCW with 0 reflex vertices.
    if cells.len() == 1 {
        let poly = &cells[0];
        let n = poly.vertices.len();
        let mut pts = Vec::with_capacity(n);
        for &v in &poly.vertices {
            pts.push(norm_point(v, x_lo, sx, y_lo, sy)?);
        }
        let mut edges = Vec::with_capacity(n);
        for i in 0..n {
            if let Some(e) = NormEdge::from_points(&pts[i], &pts[(i + 1) % n]) {
                edges.push(e);
            }
        }
        return Ok((edges, true));
    }

    // Group all normalized directed cell edges by canonical supporting line `(a, b, c)` where
    // the first non-zero of `(a, b)` is `1`. Track forward (`p1 < p2` along parameter `t`) vs
    // backward (`p2 < p1`) 1D intervals on each line so even partial-overlap T-junctions cancel
    // cleanly and consecutive collinear edges coalesce automatically.
    type LineKey = (WideRational, WideRational, WideRational);
    struct LineBuckets {
        vertical: bool,
        fwd: Vec<(WideRational, WideRational)>,
        bwd: Vec<(WideRational, WideRational)>,
    }

    let mut by_line: BTreeMap<LineKey, LineBuckets> = BTreeMap::new();
    let mut all_norm_verts: Vec<WidePt> = Vec::new();

    for cell in cells {
        let n = cell.vertices.len();
        let mut pts = Vec::with_capacity(n);
        for &v in &cell.vertices {
            let np = norm_point(v, x_lo, sx, y_lo, sy)?;
            all_norm_verts.push(np.clone());
            pts.push(np);
        }
        for i in 0..n {
            let p1 = &pts[i];
            let p2 = &pts[(i + 1) % n];
            let du = p2.u.sub(&p1.u);
            let dv = p2.v.sub(&p1.v);
            if du.is_zero() && dv.is_zero() {
                continue;
            }
            // Canonical undirected line: a*u + b*v + c = 0, first non-zero of (a, b) is 1.
            let a_raw = dv.neg();
            let b_raw = du;
            let c_raw = dv.mul(&p1.u).sub(&b_raw.mul(&p1.v));
            let lead = if !a_raw.is_zero() { &a_raw } else { &b_raw };
            let key = (
                a_raw.checked_div_wide(lead)?,
                b_raw.checked_div_wide(lead)?,
                c_raw.checked_div_wide(lead)?,
            );
            let vertical = key.1.is_zero();
            let (t1, t2) = if vertical {
                (p1.v.clone(), p2.v.clone())
            } else {
                (p1.u.clone(), p2.u.clone())
            };
            let entry = by_line.entry(key).or_insert_with(|| LineBuckets {
                vertical,
                fwd: Vec::new(),
                bwd: Vec::new(),
            });
            if t1 < t2 {
                entry.fwd.push((t1, t2));
            } else {
                entry.bwd.push((t2, t1));
            }
        }
    }

    let point_on_line = |key: &LineKey, vertical: bool, t: &WideRational| -> WidePt {
        if vertical {
            // 1*u + 0*v + c = 0 => u = -c, v = t
            WidePt {
                u: key.2.neg(),
                v: t.clone(),
            }
        } else {
            // a*u + b*v + c = 0 (b != 0) => v = -(a*t + c) / b
            let v = key
                .0
                .mul(t)
                .add(&key.2)
                .neg()
                .checked_div_wide(&key.1)
                .expect("non-zero b");
            WidePt { u: t.clone(), v }
        }
    };

    let mut edges = Vec::new();
    for (key, buckets) in &by_line {
        let net_fwd = subtract_closed_1d(&buckets.fwd, &buckets.bwd);
        let net_bwd = subtract_closed_1d(&buckets.bwd, &buckets.fwd);
        for (t_lo, t_hi) in net_fwd {
            let p1 = point_on_line(key, buckets.vertical, &t_lo);
            let p2 = point_on_line(key, buckets.vertical, &t_hi);
            if let Some(e) = NormEdge::from_points(&p1, &p2) {
                edges.push(e);
            }
        }
        for (t_lo, t_hi) in net_bwd {
            let p1 = point_on_line(key, buckets.vertical, &t_hi);
            let p2 = point_on_line(key, buckets.vertical, &t_lo);
            if let Some(e) = NormEdge::from_points(&p1, &p2) {
                edges.push(e);
            }
        }
    }

    // Exact if-and-only-if convexity check: R is a single connected convex polygon iff every cell
    // vertex lies on the inward half-plane of every remaining net boundary edge.
    let mut is_convex = !edges.is_empty();
    'conv: for e in &edges {
        for v in &all_norm_verts {
            if e.a.mul(&v.u).add(&e.b.mul(&v.v)).add(&e.c).is_negative() {
                is_convex = false;
                break 'conv;
            }
        }
    }

    Ok((edges, is_convex))
}

fn l_inf_margin_to_edges(u: &WideRational, v: &WideRational, edges: &[NormEdge]) -> WideRational {
    let mut best = wide_half();
    for e in edges {
        let d = e.l_inf_dist(u, v);
        if d < best {
            best = d;
            if best.is_zero() {
                break;
            }
        }
    }
    best
}

/// Fast `O(k)` upper bound on the normalized box margin of a single convex cell from its bounding
/// box: `min((max_x - min_x) / (2 * S_x), (max_y - min_y) / (2 * S_y))`.
pub fn cell_bbox_margin_upper_bound(
    poly: &Polygon,
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
) -> Result<WideRational, CoreError> {
    let sx = WideRational::from_rational(x_hi).sub(&WideRational::from_rational(x_lo));
    let sy = WideRational::from_rational(y_hi).sub(&WideRational::from_rational(y_lo));
    if !sx.is_positive() || !sy.is_positive() {
        return Ok(WideRational::zero());
    }
    let (min_x, max_x, min_y, max_y) = poly.bounding_box();
    let dx = WideRational::from_rational(max_x).sub(&WideRational::from_rational(min_x));
    let dy = WideRational::from_rational(max_y).sub(&WideRational::from_rational(min_y));
    let mx = dx.checked_div_wide(&sx.times(2))?;
    let my = dy.checked_div_wide(&sy.times(2))?;
    Ok(if mx <= my { mx } else { my })
}

/// Exact normalized box margin of an arbitrary point `pt` inside a region `R` represented by its
/// constituent convex cells `cells`. Returns `0` if `pt` lies outside every cell of `R`.
pub fn point_margin_in_region(
    pt: Point2D,
    cells: &[Polygon],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
) -> Result<WideRational, CoreError> {
    if cells.is_empty() {
        return Ok(WideRational::zero());
    }
    let mut inside = false;
    for cell in cells {
        if cell.contains(pt)? {
            inside = true;
            break;
        }
    }
    if !inside {
        return Ok(WideRational::zero());
    }
    let x_lo_w = WideRational::from_rational(x_lo);
    let y_lo_w = WideRational::from_rational(y_lo);
    let sx = WideRational::from_rational(x_hi.checked_sub(x_lo)?);
    let sy = WideRational::from_rational(y_hi.checked_sub(y_lo)?);
    if !sx.is_positive() || !sy.is_positive() {
        return Ok(WideRational::zero());
    }
    let (edges, _) = extract_region_boundary_edges(cells, &x_lo_w, &sx, &y_lo_w, &sy)?;
    let np = norm_point(pt, &x_lo_w, &sx, &y_lo_w, &sy)?;
    Ok(l_inf_margin_to_edges(&np.u, &np.v, &edges))
}

/// Solves a single convex region (given by its inward-oriented normalized boundary edges) for its
/// exact maximum-margin witness and margin.
fn solve_convex_margin(edges: &[NormEdge]) -> Option<(WideRational, WideRational, WideRational)> {
    let neg_one = WideRational::one().neg();
    let constraints: Vec<Lin3> = edges
        .iter()
        .map(|e| Lin3 {
            a: e.a.clone(),
            b: e.b.clone(),
            e: neg_one.clone(),
            d: e.c.clone(),
        })
        .collect();
    let (u_raw, v_raw, m_opt) = solve_lp3(&constraints)?;
    let (u, v) = canonical_witness_at_margin(&constraints, &m_opt, (u_raw, v_raw));
    Some((u, v, m_opt))
}

/// Exact disjunctive branch-and-bound on one convex cell `cell_constraints` (`p in C_i`) against
/// all real boundary edges `boundary` of a non-convex region `R`.
fn branch_and_bound_cell(
    constraints: &mut Vec<Lin3>,
    boundary: &[NormEdge],
    branched: &mut [bool],
    best: &mut Option<(WideRational, WideRational, WideRational)>,
) {
    let Some((u_raw, v_raw, m_ub)) = solve_lp3(constraints) else {
        return;
    };
    if let Some((_, _, ref best_m)) = best {
        if m_ub < *best_m {
            return;
        }
    }
    let (u, v) = canonical_witness_at_margin(constraints, &m_ub, (u_raw, v_raw));

    // Check exact margin against every real boundary edge; find most violated edge if any.
    let mut worst_idx: Option<usize> = None;
    let mut worst_dist = m_ub.clone();
    for (idx, e) in boundary.iter().enumerate() {
        let d = e.l_inf_dist(&u, &v);
        if d < worst_dist {
            worst_dist = d;
            worst_idx = Some(idx);
        }
    }

    // Even if this candidate is infeasible at m_ub, (u, v) itself is inside C_i <= R and achieves
    // exact margin `worst_dist` — use it to raise the incumbent lower bound immediately!
    let update_best =
        |cand_u: WideRational,
         cand_v: WideRational,
         cand_m: WideRational,
         best: &mut Option<(WideRational, WideRational, WideRational)>| {
            let take = match best {
                None => true,
                Some((bu, bv, bm)) => {
                    cand_m > *bm || (cand_m == *bm && (&cand_u, &cand_v) < (bu, bv))
                }
            };
            if take {
                *best = Some((cand_u, cand_v, cand_m));
            }
        };

    if worst_idx.is_none() {
        update_best(u, v, m_ub, best);
        return;
    }

    update_best(u, v, worst_dist, best);
    let idx = worst_idx.unwrap();
    if branched[idx] {
        // Guard against impossible re-branching (every child already enforces one piece of `idx`).
        return;
    }
    branched[idx] = true;
    for piece in boundary[idx].disjunctive_pieces() {
        constraints.push(piece);
        branch_and_bound_cell(constraints, boundary, branched, best);
        constraints.pop();
    }
    branched[idx] = false;
}

/// Computes the exact maximum-margin witness and normalized box margin for any 2D region `R`
/// (single convex cell, convex multi-cell union, non-convex union, or union with holes).
pub fn region_max_margin(
    cells: &[Polygon],
    x_lo: Rational,
    x_hi: Rational,
    y_lo: Rational,
    y_hi: Rational,
) -> Result<RegionMargin2D, CoreError> {
    if cells.is_empty() {
        return Err(CoreError::Internal(
            "cannot compute region margin of empty cell list".to_string(),
        ));
    }
    let x_lo_w = WideRational::from_rational(x_lo);
    let y_lo_w = WideRational::from_rational(y_lo);
    let sx = WideRational::from_rational(x_hi.checked_sub(x_lo)?);
    let sy = WideRational::from_rational(y_hi.checked_sub(y_lo)?);
    if !sx.is_positive() || !sy.is_positive() {
        return Err(CoreError::InvalidRange(
            "2D region margin requires positive spans on both axes".to_string(),
        ));
    }

    let (boundary, is_convex) = extract_region_boundary_edges(cells, &x_lo_w, &sx, &y_lo_w, &sy)?;
    if boundary.is_empty() {
        return Err(CoreError::Internal(
            "region boundary has no edges".to_string(),
        ));
    }

    if is_convex {
        let (u, v, margin) = solve_convex_margin(&boundary).ok_or_else(|| {
            CoreError::Internal("convex region max-margin LP unexpectedly infeasible".to_string())
        })?;
        let witness = denorm_point(&u, &v, &x_lo_w, &sx, &y_lo_w, &sy)?;
        return Ok(RegionMargin2D { witness, margin });
    }

    // Non-convex region (or region with holes): exact disjunctive branch-and-bound over each
    // convex cell C_i of R, seeded with per-cell LPs verified against the full boundary.
    let zero = WideRational::zero();
    let neg_one = WideRational::one().neg();
    let mut best: Option<(WideRational, WideRational, WideRational)> = None;

    // Seed incumbent from every cell's own convex max-margin point (fast high lower bound).
    let mut norm_cells: Vec<Vec<NormEdge>> = Vec::with_capacity(cells.len());
    for cell in cells {
        let mut pts = Vec::with_capacity(cell.vertices.len());
        for &v in &cell.vertices {
            pts.push(norm_point(v, &x_lo_w, &sx, &y_lo_w, &sy)?);
        }
        let mut cell_edges = Vec::with_capacity(pts.len());
        for i in 0..pts.len() {
            if let Some(e) = NormEdge::from_points(&pts[i], &pts[(i + 1) % pts.len()]) {
                cell_edges.push(e);
            }
        }
        if let Some((cu, cv, _)) = solve_convex_margin(&cell_edges) {
            let cm = l_inf_margin_to_edges(&cu, &cv, &boundary);
            let take = match &best {
                None => true,
                Some((bu, bv, bm)) => cm > *bm || (cm == *bm && (&cu, &cv) < (bu, bv)),
            };
            if take {
                best = Some((cu, cv, cm));
            }
        }
        norm_cells.push(cell_edges);
    }

    let mut branched = vec![false; boundary.len()];
    for cell_edges in &norm_cells {
        let mut constraints: Vec<Lin3> = Vec::with_capacity(cell_edges.len() + boundary.len() + 4);
        // Point (u, v) must stay inside convex cell C_i (note: e = 0, so the box itself may cross
        // phantom edges into neighboring cells of R!).
        for ce in cell_edges {
            constraints.push(Lin3 {
                a: ce.a.clone(),
                b: ce.b.clone(),
                e: zero.clone(),
                d: ce.c.clone(),
            });
        }
        // Only the 4 outer box walls span [0, 1] without allowing endpoint bbox clearance;
        // every other boundary edge enters on demand via disjunctive branch-and-bound.
        let one = WideRational::one();
        constraints.push(Lin3 {
            a: one.clone(),
            b: zero.clone(),
            e: neg_one.clone(),
            d: zero.clone(),
        });
        constraints.push(Lin3 {
            a: neg_one.clone(),
            b: zero.clone(),
            e: neg_one.clone(),
            d: one.clone(),
        });
        constraints.push(Lin3 {
            a: zero.clone(),
            b: one.clone(),
            e: neg_one.clone(),
            d: zero.clone(),
        });
        constraints.push(Lin3 {
            a: zero.clone(),
            b: neg_one.clone(),
            e: neg_one.clone(),
            d: one.clone(),
        });
        branch_and_bound_cell(&mut constraints, &boundary, &mut branched, &mut best);
    }

    let (u, v, margin) = best.ok_or_else(|| {
        CoreError::Internal("non-convex region max-margin solver found no witness".to_string())
    })?;
    let witness = denorm_point(&u, &v, &x_lo_w, &sx, &y_lo_w, &sy)?;
    Ok(RegionMargin2D { witness, margin })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(n: i128, d: i128) -> Rational {
        Rational::new(n, d).unwrap()
    }

    fn pt(x: Rational, y: Rational) -> Point2D {
        Point2D { x, y }
    }

    fn poly(coords: &[(i128, i128)]) -> Polygon {
        Polygon::from_ccw_vertices(
            coords
                .iter()
                .map(|&(x, y)| pt(Rational::from_int(x), Rational::from_int(y)))
                .collect(),
        )
        .unwrap()
        .unwrap()
    }

    #[test]
    fn margin_1d_and_interval_intersections_are_exact() {
        let oc = |lo: Rational, hi: Rational| Interval {
            lo,
            lo_inc: false,
            hi,
            hi_inc: true,
        };
        let full = Interval::closed(r(0, 1), r(100, 1)).unwrap();
        assert_eq!(interval_margin(full, r(0, 1), r(100, 1)).unwrap(), r(1, 2));

        let sub = oc(r(20, 1), r(70, 1));
        assert_eq!(interval_margin(sub, r(0, 1), r(100, 1)).unwrap(), r(1, 4));

        let point = Interval::point(r(50, 1));
        assert_eq!(
            interval_margin(point, r(0, 1), r(100, 1)).unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            interval_margin(full, r(50, 1), r(50, 1)).unwrap(),
            Rational::ZERO
        );

        let a = vec![
            Interval::closed(r(0, 1), r(30, 1)).unwrap(),
            oc(r(50, 1), r(80, 1)),
        ];
        let b = vec![
            Interval::closed(r(30, 1), r(50, 1)).unwrap(),
            Interval::open(r(60, 1), r(90, 1)),
        ];
        let inter = intersect_intervals(&a, &b);
        assert_eq!(
            inter,
            vec![Interval::point(r(30, 1)), oc(r(60, 1), r(80, 1))]
        );
    }

    #[test]
    fn rectangle_ridge_picks_centered_midpoint_and_respects_box_scaling() {
        // Rectangle [0, 100] x [0, 20] inside box [0, 100] x [0, 100]:
        // Max normalized margin is 20 / (2 * 100) = 1/10 along y=10, x in [10, 90].
        // Canonical ridge centroid must be (50, 10).
        let rect = poly(&[(0, 0), (100, 0), (100, 20), (0, 20)]);
        let res = region_max_margin(&[rect], r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        assert_eq!(res.margin, r(1, 10));
        assert_eq!(res.witness, pt(r(50, 1), r(10, 1)));

        // Same rectangle inside scaled box [0, 1000] x [0, 20]:
        // u in [0, 1/10], v in [0, 1] -> max normalized square has half-side 1/20 at (50, 10).
        let rect2 = poly(&[(0, 0), (100, 0), (100, 20), (0, 20)]);
        let res2 = region_max_margin(&[rect2], r(0, 1), r(1000, 1), r(0, 1), r(20, 1)).unwrap();
        assert_eq!(res2.margin, r(1, 20));
        assert_eq!(res2.witness, pt(r(50, 1), r(10, 1)));
    }

    #[test]
    fn phantom_diagonal_split_recovers_full_region_margin() {
        // Square [0, 100] x [0, 100] split by a phantom diagonal (0,0) -> (100,100).
        // Each triangle alone has max margin 1/4; the merged region has max margin 1/2 at (50, 50).
        let t1 = poly(&[(0, 0), (100, 0), (100, 100)]);
        let t2 = poly(&[(0, 0), (100, 100), (0, 100)]);
        let m_t1 = region_max_margin(
            std::slice::from_ref(&t1),
            r(0, 1),
            r(100, 1),
            r(0, 1),
            r(100, 1),
        )
        .unwrap();
        assert_eq!(m_t1.margin, r(1, 4));

        let merged = region_max_margin(&[t1, t2], r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        assert_eq!(merged.margin, r(1, 2));
        assert_eq!(merged.witness, pt(r(50, 1), r(50, 1)));
    }

    #[test]
    fn non_convex_l_shape_and_region_with_hole_beat_every_grid_point() {
        // Non-convex L-shape inside [0, 100] x [0, 100] missing [70, 100] x [50, 100], split at
        // y=50 into cell A = [0, 100] x [0, 50] and cell B = [0, 70] x [50, 100]. Each cell alone
        // has margin 1/4, while the merged L-shape fits [0, 70] x [0, 70] (center (35, 35), margin 7/20),
        // STRICTLY LARGER than EITHER cell alone (25/100 = 1/4)!
        let cell_a = poly(&[(0, 0), (100, 0), (100, 50), (70, 50), (0, 50)]);
        let cell_b = poly(&[(0, 50), (70, 50), (70, 100), (0, 100)]);
        let cells = vec![cell_a.clone(), cell_b.clone()];
        let ma = region_max_margin(&[cell_a], r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        let mb = region_max_margin(&[cell_b], r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        assert_eq!(ma.margin, r(1, 4));
        assert_eq!(mb.margin, r(1, 4));

        let res = region_max_margin(&cells, r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        // Wait: [0, 70] x [0, 100] is completely inside the L-shape -> square of side 70 fits anywhere
        // with x=35, y in [35, 65], margin = 35/100 = 7/20!
        assert_eq!(res.margin, r(7, 20));
        assert_eq!(
            point_margin_in_region(res.witness, &cells, r(0, 1), r(100, 1), r(0, 1), r(100, 1))
                .unwrap(),
            res.margin
        );
        // Check against a dense 20x20 grid inside the L-shape.
        for gx in 0..=20 {
            for gy in 0..=20 {
                let p = pt(r(gx * 5, 1), r(gy * 5, 1));
                let pm = point_margin_in_region(p, &cells, r(0, 1), r(100, 1), r(0, 1), r(100, 1))
                    .unwrap();
                assert!(
                    pm <= res.margin,
                    "grid point {} beat witness: {} > {}",
                    p,
                    pm,
                    res.margin
                );
            }
        }

        // Square [0, 100]^2 with interior hole [40, 60] x [40, 60] removed (4 surrounding cells).
        // Max inscribed square fits in [0, 40] x [0, 100] (side 40 -> margin 20/100 = 1/5).
        let hole_cells = vec![
            poly(&[(0, 0), (100, 0), (100, 40), (60, 40), (40, 40), (0, 40)]),
            poly(&[(0, 60), (40, 60), (60, 60), (100, 60), (100, 100), (0, 100)]),
            poly(&[(0, 40), (40, 40), (40, 60), (0, 60)]),
            poly(&[(60, 40), (100, 40), (100, 60), (60, 60)]),
        ];
        let hole_res =
            region_max_margin(&hole_cells, r(0, 1), r(100, 1), r(0, 1), r(100, 1)).unwrap();
        assert_eq!(hole_res.margin, r(1, 5));
        assert_eq!(
            point_margin_in_region(
                hole_res.witness,
                &hole_cells,
                r(0, 1),
                r(100, 1),
                r(0, 1),
                r(100, 1),
            )
            .unwrap(),
            r(1, 5)
        );
    }

    #[test]
    fn polygon_intersection_is_exact() {
        let a = poly(&[(0, 0), (60, 0), (60, 60), (0, 60)]);
        let b = poly(&[(20, 10), (80, 10), (80, 50), (20, 50)]);
        let inter = poly_intersect(&a, &b).unwrap().unwrap();
        assert_eq!(inter.area().unwrap(), r(40 * 40, 1));
        assert_eq!(inter.centroid().unwrap(), pt(r(40, 1), r(30, 1)));

        let disjoint = poly(&[(70, 0), (90, 0), (90, 20), (70, 20)]);
        assert!(poly_intersect(&a, &disjoint).unwrap().is_none());
    }

    #[test]
    fn coalesce_intervals_merges_touching_and_preserves_open_point_gaps() {
        let mk = |lo, lo_inc, hi, hi_inc| Interval {
            lo,
            lo_inc,
            hi,
            hi_inc,
        };
        let a = mk(r(20, 1), true, r(335, 10), true);
        let b = mk(r(335, 10), false, r(445, 10), true);
        assert_eq!(
            coalesce_intervals(vec![b, a]),
            vec![mk(r(20, 1), true, r(445, 10), true)]
        );

        // Open single-point gap at 50 must NOT be merged.
        let left = mk(r(0, 1), true, r(50, 1), false);
        let right = mk(r(50, 1), false, r(100, 1), true);
        assert_eq!(coalesce_intervals(vec![left, right]), vec![left, right]);

        // Closed point [50, 50] bridges the gap cleanly.
        let pt50 = Interval::point(r(50, 1));
        assert_eq!(
            coalesce_intervals(vec![right, pt50, left]),
            vec![mk(r(0, 1), true, r(100, 1), true)]
        );
    }

    /// Intersects two lines a1*x + b1*y + c1 = 0 and a2*x + b2*y + c2 = 0 in exact i128 Rational.
    fn line_hit(l1: (i128, i128, i128), l2: (i128, i128, i128)) -> Point2D {
        let det = l1.0 * l2.1 - l2.0 * l1.1;
        let x = Rational::new(l1.1 * l2.2 - l2.1 * l1.2, det).unwrap();
        let y = Rational::new(l2.0 * l1.2 - l1.0 * l2.2, det).unwrap();
        Point2D { x, y }
    }

    #[test]
    fn poly_intersect_survives_prime_slope_coprime_polygons() {
        // Two overlapping CCW triangles from 6-digit prime lines whose vertices have ~34-bit
        // denominators; unnormalized Rational halfspace clipping overflows i128, whereas
        // WideRational clipping succeeds and yields exact vertices fitting inside i128.
        let la = [
            (100_003i128, 100_019, -9_000_000),
            (-100_043, 100_049, 1_000_000),
            (100_057, -200_003, 6_000_000),
        ];
        let lb = [
            (100_103i128, 100_109, -9_100_000),
            (-100_129, 100_151, 900_000),
            (100_153, -200_009, 5_900_000),
        ];
        let make_ccw_tri = |lines: [(i128, i128, i128); 3]| {
            let mut pts = vec![
                line_hit(lines[0], lines[1]),
                line_hit(lines[1], lines[2]),
                line_hit(lines[2], lines[0]),
            ];
            let dx1 =
                WideRational::from_rational(pts[1].x).sub(&WideRational::from_rational(pts[0].x));
            let dy1 =
                WideRational::from_rational(pts[1].y).sub(&WideRational::from_rational(pts[0].y));
            let dx2 =
                WideRational::from_rational(pts[2].x).sub(&WideRational::from_rational(pts[0].x));
            let dy2 =
                WideRational::from_rational(pts[2].y).sub(&WideRational::from_rational(pts[0].y));
            if dx1.mul(&dy2).sub(&dy1.mul(&dx2)).is_negative() {
                pts.swap(1, 2);
            }
            Polygon::from_verified_ccw_vertices(pts).starting_at_least_vertex()
        };
        let pa = make_ccw_tri(la);
        let pb = make_ccw_tri(lb);
        let inter = poly_intersect(&pa, &pb)
            .expect("WideRational clipping must not overflow i128")
            .expect("triangles overlap with positive area");
        assert!(inter.wide_area().unwrap().is_positive());
        // Every vertex of the clipped intersection must satisfy every inward half-plane of pa and pb.
        let check_in = |poly: &Polygon, pt: Point2D| {
            let px = WideRational::from_rational(pt.x);
            let py = WideRational::from_rational(pt.y);
            let n = poly.vertices.len();
            for i in 0..n {
                let a = poly.vertices[i];
                let b = poly.vertices[(i + 1) % n];
                let ax = WideRational::from_rational(a.x);
                let ay = WideRational::from_rational(a.y);
                let bx = WideRational::from_rational(b.x);
                let by = WideRational::from_rational(b.y);
                let cross = bx
                    .sub(&ax)
                    .mul(&py.sub(&ay))
                    .sub(&by.sub(&ay).mul(&px.sub(&ax)));
                assert!(
                    !cross.is_negative(),
                    "clipped vertex outside parent polygon"
                );
            }
        };
        for &v in &inter.vertices {
            check_in(&pa, v);
            check_in(&pb, v);
        }
    }

    #[test]
    fn cell_bbox_margin_upper_bound_survives_coprime_65bit_denominators() {
        // Two coprime 65-bit denominators whose Rational subtraction overflows i128.
        let d1: i128 = (1i128 << 64) + 13;
        let d2: i128 = (1i128 << 64) + 37;
        let p0 = Point2D {
            x: Rational::new(1, d1).unwrap(),
            y: Rational::new(1, d1).unwrap(),
        };
        let p1 = Point2D {
            x: Rational::new(10, d2).unwrap(),
            y: Rational::new(1, d1).unwrap(),
        };
        let p2 = Point2D {
            x: Rational::new(10, d2).unwrap(),
            y: Rational::new(10, d2).unwrap(),
        };
        let tri = Polygon::from_verified_ccw_vertices(vec![p0, p1, p2]);
        let ub = cell_bbox_margin_upper_bound(&tri, r(0, 1), r(1, 1), r(0, 1), r(1, 1))
            .expect("WideRational bbox subtraction must not overflow i128");
        assert!(ub.is_positive());
    }

    #[test]
    fn region_max_margin_survives_prime_slope_3x3_overflow() {
        // Triangle formed by 5-digit coprime prime lines whose vertex denominators are ~28 bits;
        // naive i128 3x3 Seidel LP intermediates exceed 127 bits, while WideRational solves
        // exactly and returns a 45-bit witness matching point_margin_in_region.
        let lines = [
            (10_007i128, 10_009, -1_000_000),
            (-10_037, 10_039, 100_000),
            (10_061, -20_011, 600_000),
        ];
        let mut pts = vec![
            line_hit(lines[0], lines[1]),
            line_hit(lines[1], lines[2]),
            line_hit(lines[2], lines[0]),
        ];
        let dx1 = WideRational::from_rational(pts[1].x).sub(&WideRational::from_rational(pts[0].x));
        let dy1 = WideRational::from_rational(pts[1].y).sub(&WideRational::from_rational(pts[0].y));
        let dx2 = WideRational::from_rational(pts[2].x).sub(&WideRational::from_rational(pts[0].x));
        let dy2 = WideRational::from_rational(pts[2].y).sub(&WideRational::from_rational(pts[0].y));
        if dx1.mul(&dy2).sub(&dy1.mul(&dx2)).is_negative() {
            pts.swap(1, 2);
        }
        let tri = Polygon::from_ccw_vertices(pts).unwrap().unwrap();
        let rm = region_max_margin(
            std::slice::from_ref(&tri),
            r(0, 1),
            r(100, 1),
            r(0, 1),
            r(100, 1),
        )
        .expect("WideRational 3x3 LP must survive coprime prime slopes");
        assert!(rm.margin.is_positive());
        let pm = point_margin_in_region(
            rm.witness,
            std::slice::from_ref(&tri),
            r(0, 1),
            r(100, 1),
            r(0, 1),
            r(100, 1),
        )
        .unwrap();
        assert_eq!(pm, rm.margin);
    }
}
