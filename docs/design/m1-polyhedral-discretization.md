# M1.1 Subsystem Design — Exact 2D Convex-Polytope Discretization

> Governs M1.1 (`crates/graphula-core/src/poly2d.rs`, `graphula atlas2d`). Linked from [docs/DESIGN.md](../DESIGN.md) §5.
> Status: active implementation spec, 2026-11-29.

## 1. Problem

Many tax, financial, and categorization boundaries depend jointly on two continuous parameters:
- **Taxes:** `salary × pretax_401k` (diagonal AGI lines `salary - pretax_401k = T` intersecting vertical payroll thresholds `salary = 168600`, `salary = 200000`).
- **Categorization:** `anomaly_score × trust_score` (diagonal composite-risk decision lines `0.65*x - 0.35*y = T` intersecting axis-aligned signal thresholds `anomaly_score = 70`).

1D slicing holds the second axis constant and cannot expose 2D regime geometry, area coverage, or joint partial derivatives $(\partial f/\partial x, \partial f/\partial y)$.

## 2. Exact Convex-Polygon Partition (`Pwa2D`)

1. **Domain:** Initial bounding box $[x_{\min}, x_{\max}] \times [y_{\min}, y_{\max}]$ represented as a counter-clockwise convex polygon of exact rational vertices `(Rational, Rational)`.
2. **Cell payload:** `Affine2D { ax, ay, c }` representing `ax * x + ay * y + c` (for `Num`), `String` (for `Sym`), `BTreeSet<String>` (for `Set`), or `bool` (for conditions), wrapped in `CellVal<Outcome<...>>`.
3. **Exact half-space splitting (Sutherland-Hodgman):**
   - For any linear guard $L(x, y) = a x + b y + c = 0$ on a convex polygon $P$:
     - Classify vertices by exact sign of $L(v_i)$.
     - If signs appear on both sides of zero, compute exact rational edge intersections $v^* = v_i + \frac{L(v_i)}{L(v_i) - L(v_{i+1})}(v_{i+1} - v_i)$ and emit two disjoint convex polygons $P^+$ ($L \ge 0$) and $P^-$ ($L \le 0$).
     - Discard zero-area polygons (exact shoelace `area2 == 0`).
   - Interior witness point: exact vertex centroid $\bar{v} = \frac{1}{k}\sum_{i=1}^k v_i$, guaranteed strictly interior to any non-degenerate convex polygon.
4. **Refinement & Adjacency:**
   - Binary/multi-output refinement clips cell polygons against each other (exact convex-polygon intersection via half-plane clipping).
   - Two final 2D regimes are **adjacent** when their boundaries share a collinear edge segment of positive length; adjacency edges record the shared segment endpoints and exact transition kind (`Cliff`, `LabelFlip`, `Kink`, `StatusChange`, `RuleChange`).
5. **Combinatorial guard:** Enforce a configurable cell limit (`--max-cells`, default `2048`) returning a clean `CellLimitExceeded` error rather than exhausting memory on pathological inputs.

## 3. Verification

- Sum of exact areas of all 2D regime polygons equals $(x_{\max} - x_{\min}) \cdot (y_{\max} - y_{\min})$ identically (exact rational equality!).
- Evaluating the 1D/point engine at every 2D polygon's interior centroid matches the polygon's `Affine2D` / `Sym` / `Set` value identically for every output node.
