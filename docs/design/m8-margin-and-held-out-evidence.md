# M8: Margin of a Tuned Region and Held-Out / K-Fold Evidence

> Status: design document for milestone M8 (`M8.1`, `M8.2`, `M8.3`), governing changes in `crates/graphula-ir`, `crates/graphula-core`, `crates/graphula-cli`, `crates/graphula-ffi`, `bindings/go`, `bindings/python`, `hack/generate_brand_corpus.py`, `docs/case-study-pareto-wall.md`, and `hack/acceptance/m8.sh`.
> Answers `docs/DESIGN.md` §3 findings **R7** (the witness is not a margin) and **R10** (tuned metrics are in-sample).

## 1. Context & Problem

After M7, `tune` (1D) and `tune2d` (2D) partition the parameter space into exact constant-classification intervals and merged multi-cell regions (`TuneRegion2D`), labeling every boundary with the records whose class flips across it. Two structural limitations remain (findings **R7** and **R10**):

1. **Witnesses and tie-breaking do not measure safety margin (R7):**
   - In 2D, a cell's witness is its vertex centroid (`Polygon::centroid`) and tied regions break ties by area alone (`compare_region_candidates`). A long, thin region with large area can beat a compact region whose center sits far from every cliff, and even inside one convex triangle the vertex centroid can sit much closer to the slanted walls than the true center of the largest inscribed box.
   - In 1D, point intervals of width `0` remain feasible candidates unless filtered, and no normalized safety margin is reported or enforceable via constraints.
2. **Tuned metrics are purely in-sample (R10):**
   - Neither `tune` nor `tune2d` accepts a held-out corpus or runs cross-validation, so callers must script separate `calibrate` passes by hand and cannot ask a question unique to exact geometry: *which exact set of parameter values is simultaneously optimal across every cross-validation fold?*

## 2. Exact Margin Contract (M8.1)

### 2.1 Definition of Normalized Box Margin

Let the swept domain be:
- **1D:** $[x_{\text{lo}}, x_{\text{hi}}]$ with span $S_x = x_{\text{hi}} - x_{\text{lo}} \ge 0$.
- **2D:** $[x_{\text{lo}}, x_{\text{hi}}] \times [y_{\text{lo}}, y_{\text{hi}}]$ with spans $S_x = x_{\text{hi}} - x_{\text{lo}} > 0$ and $S_y = y_{\text{hi}} - y_{\text{lo}} > 0$.

For any point $p$ inside a region $R$, the **normalized box margin** $m(p, R) \in [0, 1/2]$ is the largest rational $m \ge 0$ such that the centered axis-aligned box with half-widths proportional to the swept ranges fits inside the closure $\overline{R}$:

- **1D:** $[x - m S_x, \; x + m S_x] \subseteq \overline{I}$ (defined as $0$ when $S_x = 0$). For an interval $I$ with endpoints $(a, b)$ and width $w = b - a$, the unique maximizer is the midpoint $x^* = (a + b) / 2$ with exact margin
  $$m^*(I) = \begin{cases} 0 & \text{if } S_x = 0, \\ \dfrac{w}{2 S_x} & \text{if } S_x > 0. \end{cases}$$
  Point intervals ($w = 0$) have $m^*(I) = 0$. An interval spanning the full domain has $m^*(I) = 1/2$.

- **2D:** $[x - m S_x, \; x + m S_x] \times [y - m S_y, \; y + m S_y] \subseteq \overline{R}$. Under the exact affine normalization
  $$u = \frac{x - x_{\text{lo}}}{S_x} \in [0, 1], \qquad v = \frac{y - y_{\text{lo}}}{S_y} \in [0, 1],$$
  this is the largest axis-aligned square $Q(u, v; m) = [u - m, u + m] \times [v - m, v + m]$ contained in $\overline{R_{\text{norm}}}$.

### 2.2 Exact $L_\infty$ Distance via Separating Axis Theorem (Zero Square Roots)

Let $\partial R$ be the oriented boundary of a region $R = \bigcup_{i=1}^p C_i$, computed by taking all CCW directed edges of the convex cells $C_i$, canceling opposite interior phantom pairs $(A \to B)$ and $(B \to A)$, chaining closed loops (outer boundary CCW, any holes CW), and merging consecutive collinear edges ($180^\circ$ flat vertices created by phantom lines).

For any closed boundary segment $e = \overline{p_1 p_2}$ in normalized $(u, v)$ coordinates with bounding box $[u_{\min}, u_{\max}] \times [v_{\min}, v_{\max}]$ and supporting line $a u + b v + c = 0$, a closed square $Q(u, v; r)$ intersects $e$ if and only if it overlaps $e$ along all three separating axes (horizontal, vertical, and edge normal). Therefore, the exact $L_\infty$ distance from $p = (u, v)$ to $e$ is:

$$d_\infty(p, e) = \max\!\left(0, \; u_{\min} - u, \; u - u_{\max}, \; v_{\min} - v, \; v - v_{\max}, \; \frac{|a u + b v + c|}{|a| + |b|}\right).$$

Because $R \subseteq [0, 1]^2$ is closed by $\partial R$ (which includes any outer box edges bounding $R$), for any point $p \in R$:

$$m(p, R) = \min_{e \in \partial R} d_\infty(p, e).$$

Every quantity is a pure rational function (zero floats, zero square roots).

### 2.3 Exact Max-Margin Solver in 2D (`crates/graphula-core/src/margin.rs`)

1. **Exact 3-variable Linear Program (Convex Polygons & Convex Regions):**
   When $R$ is convex (every single-cell region, plus any multi-cell region whose merged boundary $\partial R$ has one loop and no reflex vertices), $Q(u, v; m) \subseteq \overline{R_{\text{norm}}}$ is equivalent to the system of linear half-planes (oriented inward so $a_j u + b_j v + c_j \ge 0$ on $R$):
   $$a_j u + b_j v - (|a_j| + |b_j|) m + c_j \ge 0 \quad \forall e_j \in \partial R, \qquad m \ge 0.$$
   - Maximizing $m$ over this bounded 3D polytope is solved exactly using `WideRational` arithmetic (`crates/graphula-ir/src/wide.rs`) so intermediate $3 \times 3$ determinants cannot overflow `i128`.
   - At the exact optimum $m^*$, the optimal locus $F^* = \{(u, v) \in R_{\text{norm}} \mid a_j u + b_j v + c_j \ge (|a_j| + |b_j|) m^* \; \forall j\}$ is a non-empty convex 0D point, 1D segment, or 2D polygon. To break ridge ties deterministically and stay centered away from parallel walls (e.g. a long rectangle), the solver computes the exact vertex centroid of $F^*$ (unique point, segment midpoint, or polygon centroid) and maps $(u^*, v^*) \mapsto (x^*, y^*)$.

2. **Exact Disjunctive Branch-and-Bound (Non-Convex Multi-Cell Regions & Holes):**
   When a multi-cell region $R = \bigcup_{i=1}^p C_i$ has reflex vertices or interior holes, the solver iterates over its convex cells $C_1, \dots, C_p$:
   - Maintain global incumbent $(p_{\text{best}}, m_{\text{best}})$, seeded from the convex cell LPs verified against $\partial R$.
   - For cell $C_i$, form the root 3-variable LP with $p \in C_i$ and the four outer-box walls ($u \ge m$, $1 - u \ge m$, $v \ge m$, $1 - v \ge m$). Finite interior boundary segments enter on demand on violation so endpoint bbox clearance pieces are never pruned unsoundly.
   - Solve the 3-variable LP for $(p^*, m^*)$. If infeasible or $m^* < m_{\text{best}}$, prune immediately.
   - Evaluate exact $m_{\text{true}} = \min_{e \in \partial R} d_\infty(p^*, e)$.
     - If $m_{\text{true}} = m^*$, $(p^*, m^*)$ is exact and feasible for all of $\partial R$; update incumbent.
     - Otherwise pick the most violated edge $e_j \in \partial R$ ($d_\infty(p^*, e_j) < m^*$). Because $d_\infty(p, e_j) = \max_{t} f_{j,t}(p)$ over its 6 linear pieces (`u_min - u`, `u - u_max`, `v_min - v`, `v - v_max`, `+(a u + b v + c)/(|a|+|b|)`, `-(a u + b v + c)/(|a|+|b|)`), any point $(p, m)$ with $m \le d_\infty(p, e_j)$ must satisfy $m \le f_{j,t}(p)$ for at least one piece $t$. Branch on each feasible piece $t$ by adding the linear constraint $m \le f_{j,t}(p)$ to the LP.
   - **Soundness, completeness, termination:** Every leaf is verified against all of $\partial R$; child unions cover 100% of the parent feasible set; each boundary edge is branched at most once along any root-to-leaf path.
   - **Exact tie-breaking:** Among points attaining equal maximum margin $m^*$ across cells of $R$, choose the canonical witness maximizing secondary clearance (centroid of the optimal slice in the winning cell, breaking remaining ties by least `(x, y)`).

3. **Performance Preservation for Large Sweeps (`cells_count > 2048`):**
   - For single-cell regions (`pieces == 1`), no extra `RegionTracker` map state is allocated; bounding-box half-width $\min((x_{\max} - x_{\min})/(2 S_x), (y_{\max} - y_{\min})/(2 S_y))$ provides an $O(k)$ upper bound.
   - When `cells_listed == false` and `--min-margin` is absent, margin LP is only evaluated on regions that can tie or improve the incumbent best region or Pareto frontier, preserving M7.5 throughput on 291,761-cell corpora.
   - When `--min-margin` is set, the $O(k)$ bounding-box upper bound rejects infeasible narrow cells immediately before invoking the LP.
   - For multi-cell regions (`pieces > 1`), `Live` in `regions2d.rs` retains the constituent cell polygons while the region is open (and drops them as soon as the region closes and its margin/witness is computed).

### 2.4 Constraints, Selection Order & Report Schema

- **`TuneConstraints`** gains `pub min_margin: Option<Rational>`.
  - `min_margin < 0` is rejected fail-closed (`CoreError::InvalidInput`).
  - `min_margin > 1/2` is accepted as a valid constraint that no region satisfies (`best = None`, CLI exits `2`).
- **1D (`TuneInterval`):**
  - Gains `pub margin: Rational`.
  - `feasible` requires `margin >= min_margin` when set.
  - Candidate ordering on equal objective remains `margin DESC` (equivalent to `width DESC`), then `fp ASC`, `tp DESC`, `lo ASC`.
- **2D (`TuneRegion2D` & `TuneReport2D`):**
  - `TuneCell2D` keeps its cell centroid `witness` and `area` unchanged so existing M5/M7 cell invariants hold.
  - `TuneRegion2D` gains `pub margin: WideRational`, `pub witness: Point2D` (the exact max-margin witness of the region), and `pub feasible: bool`.
  - Region feasibility requires `largest_cell.feasible && margin >= min_margin`.
  - Region tie-breaking on equal objective: `margin DESC`, then `area DESC`, then `fp ASC`, `tp DESC`, `largest_cell.witness ASC`, `witness ASC` (directly answering Finding R7: compact high-margin regions beat thin slivers of equal objective).
  - Plateau (`optimal_area_fraction`, `optimal_cells_count`, `optimal_regions_count`) sums only feasible regions attaining the best objective (under `min_margin` when set).
  - `best` remains `best_region.largest_cell` for backwards compatibility with M5/M7 consumers; `best_region.witness` and `best_region.margin` carry the exact M8.1 max-margin witness and margin, and CLI text output prints the region's max-margin witness and margin clearly alongside its area.

## 3. Held-Out Evaluation & Deterministic K-Fold Consensus (M8.2)

### 3.1 Held-Out Corpus (`--held-out <file.jsonl>`)

- On `tune` and `tune2d`, an optional `--held-out <file.jsonl>` supplies labeled records not used during tuning (parsed via `parse_labeled_jsonl`, rejecting raw floats fail-closed).
- When `best` exists, Graphula evaluates every labeled record in the held-out corpus at the chosen witness (`best.witness` in 1D; `best_region.witness` in 2D) using the exact same `eval_point` classification semantics as `graphula calibrate`.
- Reported in `EvalSummary` (`held_out`): `labeled_records`, `determined_records`, `tp`, `fp`, `tn`, `fn`, `unresolved`, `outside_scope`, `precision`, `recall`, `fpr`, `fnr`, `accuracy`, `f1`, `weighted_cost`.
- Invariant verified by `hack/acceptance/m8.sh`: held-out counts equal running `graphula calibrate` on the held-out file with the swept parameter(s) fixed to the reported witness.

### 3.2 Deterministic K-Fold Evaluation & Exact Consensus Intersection (`--folds <k>`)

- `--folds <k>` requires `k >= 2` and `k <= labeled_records` (where `labeled_records` counts records carrying an expected value for `output`); otherwise fails closed (`CoreError::InvalidInput`).
- **Deterministic fold split:** Assign the `i`-th labeled record (in corpus order, `0`-indexed) to validation fold `i % k`. Fold `f` trains on `{i | i % k != f}` and validates on `{i | i % k == f}`.
- For each fold `f in 0..k`:
  1. Run exact 1D or 2D tuning on fold `f`'s training split with the exact same bounds, objective, costs, and constraints (including `--min-margin`).
  2. If fold `f` has a feasible optimum, evaluate its witness on fold `f`'s validation split (`EvalSummary`) and extract fold `f`'s **exact optimal set** $O_f$:
     - **1D:** the sorted list of disjoint `Interval`s in fold `f` that are feasible and attain fold `f`'s best objective value.
     - **2D:** the list of convex `Polygon`s belonging to feasible regions in fold `f` that attain fold `f`'s best objective value (requires each fold's cells to fit the listing/consensus budget; fails closed cleanly otherwise).
- **Exact Consensus Set $O^* = \bigcap_{f=0}^{k-1} O_f$:**
  - If any fold has no feasible optimum, $O^* = \emptyset$.
  - **1D (`Consensus1D`):** Exact pairwise interval intersection (`Interval::intersect`) across all $k$ folds, preserving exact open/closed endpoints (including point intersections `[t, t]`). Reports `intervals`, `total_width`, `width_fraction`, `empty`, `witness` (midpoint of widest consensus interval, ties by least `lo`), and `margin`.
  - **2D (`Consensus2D`):** Exact pairwise convex-polygon intersection via Sutherland-Hodgman half-plane clipping (`poly_intersect(A, B)` keeping non-degenerate area $> 0$), starting from $O_0$ and intersecting iteratively with $O_1, \dots, O_{k-1}$. Reports `cells` (canonical least-vertex ordering, sorted by centroid witness), `cells_count`, `total_area` (`WideRational`), `area_fraction` (`WideRational`), `empty`, `witness` (exact max-margin witness of the consensus union via the M8.1 solver), and `margin`.
- **Aggregate out-of-fold summary (`aggregate_val`):** Exact sum of `(tp, fp, tn, fn, unresolved, outside_scope)` across all folds with a feasible optimum, plus exact rational aggregate metrics (`precision`, `recall`, `fpr`, `fnr`, `accuracy`, `f1`, `weighted_cost`).

## 4. Case Study & Deterministic Corpus Generator (M8.3)

- Add `hack/generate_brand_corpus.py` (stdlib Python `python3 -I -B`, fixed seed, zero floats, pure exact integer JSONL) generating deterministic `train.jsonl` (120 synthetic brand-impersonation candidates) and `heldout.jsonl` (80 synthetic candidates, including `unresolved` and `outsideScope` cases) against `fixtures/brand-impersonation.json`.
- Rewrite `docs/case-study-pareto-wall.md` to walk through:
  1. Threshold Pareto frontier on the 120-record train split vs. continuous `visual_weight` breakthrough with exact box margin and 80-record held-out evaluation.
  2. Exact 2D joint `(impersonation_threshold, visual_weight)` tuning showing the optimal region, its exact max-margin witness vs. M5 centroid, `--min-margin` enforcement, held-out generalization, and 5-fold exact consensus intersection.
- Every numerical figure in `docs/case-study-pareto-wall.md` is asserted mechanically in `hack/acceptance/m8.sh`.

## 5. Verification Plan

1. **Unit & property tests (`crates/graphula-core`):**
   - Exact `margin.rs` unit tests: rectangles, triangles, pentagons, degenerate 1D spans, convex multi-cell unions split by phantom diagonals (proving region margin strictly exceeds every single-cell margin), non-convex L-shapes, and regions with interior holes.
   - Grid & M5-witness dominance tests over all labeled fixture parameter pairs AND M6 generated graphs (`margin(witness, R) >= margin(m5_witness, R)` and `>= margin(grid_pt, R)` for every point of a fixed grid inside $R$).
   - 1D and 2D exact consensus intersection unit tests + deliberate breakages (fails-before verification).
   - Overflow safety tests verifying `WideRational` LP arithmetic succeeds on prime-slope coprime polygons where naive `i128` 3x3 determinants overflow.
2. **CLI, FFI, Go SDK, Python parity:**
   - `--min-margin`, `--held-out`, `--folds` on `graphula tune` and `graphula tune2d`, matching JSON fields across `graphula-cli`, `graphula-ffi` (C/WASM), `bindings/go`, and `bindings/python`.
3. **Acceptance gate (`hack/acceptance/m8.sh`) & manifest (`hack/acceptance/phases.json`):**
   - Flip `M8` `"skeleton": false` in `hack/acceptance/phases.json` and replace the skeleton `hack/acceptance/m8.sh` with the full M8.1 + M8.2 + M8.3 proof suite.
   - Run full `sh hack/ci.sh` and `sh hack/bench.sh` to verify zero regression in `m0`–`m7`, Go tests, and 291,761-cell release throughput.
