//! Exact plane geometry the 2D tests share: point-in-polygon tests, and the points drawn in a cell.
//!
//! The predicates and `nearby` return `None` when exact arithmetic leaves `i128`, and the caller
//! counts and skips. `points_for` leaves out any point it cannot compute.

use graphula_core::{Point2D, Polygon};
use graphula_ir::Rational;

fn r(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

/// `(b - a) x (p - a)`: positive when `p` is to the left of the directed line from `a` to `b`.
/// `None` on overflow.
pub fn cross(a: Point2D, b: Point2D, p: Point2D) -> Option<Rational> {
    let abx = b.x.checked_sub(a.x).ok()?;
    let aby = b.y.checked_sub(a.y).ok()?;
    let apx = p.x.checked_sub(a.x).ok()?;
    let apy = p.y.checked_sub(a.y).ok()?;
    abx.checked_mul(apy)
        .ok()?
        .checked_sub(aby.checked_mul(apx).ok()?)
        .ok()
}

/// Strictly inside a convex polygon given in counter-clockwise order. `None` on overflow.
pub fn strictly_inside(poly: &Polygon, p: Point2D) -> Option<bool> {
    let n = poly.vertices.len();
    for i in 0..n {
        let c = cross(poly.vertices[i], poly.vertices[(i + 1) % n], p)?;
        if !c.is_positive() {
            return Some(false);
        }
    }
    Some(true)
}

/// On the boundary of a convex polygon: on the supporting line of some edge and between its ends.
pub fn on_boundary(poly: &Polygon, p: Point2D) -> Option<bool> {
    let n = poly.vertices.len();
    for i in 0..n {
        let (a, b) = (poly.vertices[i], poly.vertices[(i + 1) % n]);
        if cross(a, b, p)?.is_zero() {
            let within_x = p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x);
            let within_y = p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y);
            if within_x && within_y {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn mid(a: Point2D, b: Point2D) -> Option<Point2D> {
    let two = Rational::from_int(2);
    Some(Point2D {
        x: a.x.checked_add(b.x).ok()?.checked_div(two).ok()?,
        y: a.y.checked_add(b.y).ok()?.checked_div(two).ok()?,
    })
}

/// The witness, the midpoint of each edge pulled halfway toward the witness, and each vertex
/// pulled most of the way toward the witness.
pub fn points_for(poly: &Polygon, witness: Point2D) -> Vec<Point2D> {
    let mut pts = vec![witness];
    let n = poly.vertices.len();
    for i in 0..n {
        let (a, b) = (poly.vertices[i], poly.vertices[(i + 1) % n]);
        if let Some(edge_mid) = mid(a, b) {
            if let Some(p) = mid(edge_mid, witness) {
                pts.push(p);
            }
        }
        if let Some(half) = mid(a, witness) {
            if let Some(p) = mid(half, witness) {
                pts.push(p);
            }
        }
    }
    pts
}

/// Two small steps from `p` in different directions that stay strictly inside `poly`.
pub fn nearby(poly: &Polygon, p: Point2D) -> Option<(Point2D, Point2D)> {
    let (min_x, max_x, min_y, max_y) = poly.bounding_box();
    let mut dx = max_x.checked_sub(min_x).ok()?.checked_mul(r(1, 64)).ok()?;
    let mut dy = max_y.checked_sub(min_y).ok()?.checked_mul(r(1, 64)).ok()?;
    for _ in 0..12 {
        let a = Point2D {
            x: p.x.checked_add(dx).ok()?,
            y: p.y.checked_add(dy.checked_mul(r(1, 3)).ok()?).ok()?,
        };
        let b = Point2D {
            x: p.x.checked_sub(dx.checked_mul(r(1, 5)).ok()?).ok()?,
            y: p.y.checked_add(dy).ok()?,
        };
        if strictly_inside(poly, a)? && strictly_inside(poly, b)? {
            return Some((a, b));
        }
        dx = dx.checked_mul(r(1, 2)).ok()?;
        dy = dy.checked_mul(r(1, 2)).ok()?;
    }
    None
}
