# M9: Exact Line Search Along Any Rational Direction and Deterministic Descent

> Status: design document for milestone M9 (`M9.1`, `M9.2`, `M9.3`), governing changes in `crates/graphula-core`, `crates/graphula-cli`, `crates/graphula-ffi`, `bindings/go`, `bindings/python`, `fixtures/multi-signal-scoring*`, `docs/user/limitations.md`, `docs/user/concepts.md`, and `hack/acceptance/m9.sh`.
> Bounds `docs/DESIGN.md` §3 Assumption **A3** (full hyperplane enumeration in $d > 2$ dimensions grows as $O(n^d)$ and is intentionally out of scope).

## 1. Context & Problem

Through M8, Graphula computes exact global optima over one continuous parameter (`tune`, 1D exact intervals) and two continuous parameters (`tune2d`, 2D exact convex-cell arrangements and merged regions with exact normalized box margin, held-out evaluation, and k-fold consensus).

When a policy exposes three, four, or more continuous parameters (for example, several feature weights plus an alert threshold), enumerating every cell of the full $d$-dimensional hyperplane arrangement is geometrically intractable: $n$ linear cuts in $d$ dimensions create up to $\Theta(n^d)$ cells. Silently approximating a global $d$-dimensional optimum would violate Graphula's exactness contract.

M9 answers Assumption A3 without approximation:
1. **Exact 1D line search along any rational direction through any number of parameters (`M9.1`):** Restricting a $d$-parameter graph to an affine line $p(t) = p_0 + t \cdot d$ turns every parameter into an exact affine function of one scalar sweep variable $t$, reusing the exact 1D piecewise-affine (`Pwa`) discretization engine and event-line tuning sweep.
2. **Deterministic descent with a verifiable directional optimality certificate (`M9.2`):** Repeating exact line searches over a fixed direction set from seeded rational start points produces a reproducible improvement path in which every step is a standalone exact line search, terminating with a concrete certificate that no searched direction improves the objective at the final point.
3. **Explicit scope boundary (`M9.3`):** Every descent report and user documentation page states clearly that each 1D line and each 2D slice is exact, while a global optimum over more than two parameters is not claimed and explains why ($O(n^d)$ arrangement growth).

## 2. Exact 1D Sweep Along a Rational Direction (M9.1)

### 2.1 Parametrization and Substitution Semantics

Given a declared formula graph $G$, an exact rational origin map $p_0$, a rational direction map $d$, and a scalar sweep window $[t_{\text{lo}}, t_{\text{hi}}]$ with $t_{\text{lo}} \le t_{\text{hi}}$:

- **Validation (fail closed with `CoreError::InvalidInput` / `CoreError::InvalidRange`):**
  - Every parameter name in `origin` and `direction` must be declared in `graph.params`.
  - `direction` must contain at least one non-zero component ($d_j \ne 0$).
  - Every parameter $j$ with $d_j \ne 0$ must have an origin value $p_{0,j}$ (either explicitly supplied in `origin` or resolved from `graph.param_def(j).default`; missing both fails closed).
  - `t_lo <= t_hi` must hold.
- **Per-parameter affine substitution inside `EvalCtx`:**
  - For each parameter $j$ with $d_j \ne 0$: substitute `Affine { slope: d_j, intercept: p_{0,j} }` and treat `ParamMissing(j)` as `false`.
  - For each parameter $k \in \text{origin}$ with $d_k = 0$ (or absent from `direction`): substitute constant `Affine::constant(p_{0,k})` and treat `ParamMissing(k)` as `false`. This lets multi-parameter workflows (such as `descent` and standalone step verification) pin off-line policy knobs to the current iterate while keeping per-record feature parameters intact.
  - For every other parameter (neither in `origin` nor active in `direction`): resolve from the record's `StateInput` (or graph default / `Unresolved`) identically to `discretize_1d`.
- **Fail-closed non-affine detection:**
  - `pwa_mul` checks `Affine::checked_mul_affine` across every node of `graph.nodes` (preserving the M6 dead-node refusal contract). Whenever two expressions both have non-zero slope along $t$ — including multiplying two distinct parameters $a \cdot b$ when both $d_a \ne 0$ and $d_b \ne 0$ — the sweep fails closed with `CoreError::NonAffineSweep`.
  - Sweeping along a coordinate direction where only one factor varies ($d_a \ne 0, d_b = 0$) remains strictly affine and succeeds.

### 2.2 Exact Box Intersection Bounds

Given parameter box bounds $B = \prod_{j} [lo_j, hi_j]$ ($lo_j \le hi_j$):

For each active direction component $d_j \ne 0$:
$$t_{\text{lo}, j} = \begin{cases} (lo_j - p_{0,j}) / d_j & \text{if } d_j > 0, \\ (hi_j - p_{0,j}) / d_j & \text{if } d_j < 0, \end{cases} \qquad t_{\text{hi}, j} = \begin{cases} (hi_j - p_{0,j}) / d_j & \text{if } d_j > 0, \\ (lo_j - p_{0,j}) / d_j & \text{if } d_j < 0. \end{cases}$$

The exact line segment inside the box is:
$$t_{\text{lo}} = \max_{j:\, d_j \ne 0} t_{\text{lo}, j}, \qquad t_{\text{hi}} = \min_{j:\, d_j \ne 0} t_{\text{hi}, j}.$$

If $t_{\text{lo}} > t_{\text{hi}}$, `box_line_bounds` fails closed with `CoreError::InvalidRange`. Whenever $p_0 \in B$, $t_{\text{lo}} \le 0 \le t_{\text{hi}}$ holds automatically.

### 2.3 Coordinate-Direction Parity and Output Contract

- Setting `origin = { x: 0 }`, `direction = { x: 1 }`, and `[t_lo, t_hi] = [lo, hi]` yields $x(t) = 1 \cdot t + 0 = \text{Affine::identity()}$, producing intervals, counts, margins, witnesses, flip IDs, best interval, and Pareto frontier identical to `tune_1d` on `x` over `[lo, hi]`.
- `tune_line` returns `TuneLineReport`:
  - `origin`: resolved `BTreeMap<String, Rational>` covering all pinned and swept parameters.
  - `direction`: active non-zero `BTreeMap<String, Rational>` components.
  - `report`: the exact `TuneReport` over scalar parameter $t \in [t_{\text{lo}}, t_{\text{hi}}]$ (exact constant-count intervals, normalized 1D box margin `width / (2 * (t_hi - t_lo))`, midpoint witnesses, `left_flip_ids`, `right_flip_ids`, `best`, and exact `(FPR, Recall)` Pareto frontier).
  - `best_point`: when `report.best` is `Some(b)`, the exact rational coordinates $p_j^* = p_{0,j} + b.\text{witness} \cdot d_j$ for every parameter in `origin`.
- On CLI `graphula tune`:
  - `--direction p1=d1,p2=d2,...` (repeatable) activates directional mode (mutually exclusive with `--param`/`--axis`).
  - `--origin p1=v1,p2=v2,...` (repeatable, optional; defaults omitted active parameters from `graph.param_def(j).default`, and pins any extra listed parameters).
  - `--min` / `--max` specify $t_{\text{lo}}$ / $t_{\text{hi}}$ directly, or default to exact `box_line_bounds` derived from declared graph parameter `min`/`max` bounds.
  - Supports `--objective`, `--fp-cost`, `--fn-cost`, `--max-fpr`, `--min-precision`, `--min-recall`, `--min-margin`, `--held-out`, `--folds`, `--strict-missing`, and `--json`. Single-axis `tune --param` output remains byte-for-byte unchanged.

## 3. Deterministic Descent and Optimality Certificate (M9.2)

### 3.1 Parameters, Direction Sets, and Seeded Starts

`descent` operates over an ordered list of $D \ge 1$ declared parameters $P = (p_1, \dots, p_D)$ with exact box bounds $B = \prod_{j=1}^D [lo_j, hi_j]$ (resolved from declared graph `min`/`max` or overridden via `--bounds p=lo:hi`):

- **Fixed direction sets:**
  - `coordinate` (default): the $D$ canonical unit vectors $e_1, \dots, e_D$.
  - `coordinate+diagonal`: the $D$ unit vectors plus all pairwise diagonals $e_i + e_j$ and $e_i - e_j$ for $1 \le i < j \le D$ ($D^2$ directions total).
  - Custom explicit set via repeatable `--direction p1=d1,p2=d2,...` (validated non-zero and restricted to declared graph parameters).
  - Any direction that hits `NonAffineSweep` fails closed rather than being silently skipped.
- **Deterministic seeded starts (zero floats):**
  - Uses a pure 64-bit `SplitMix64` PRNG keyed by `seed: u64` (default `0`).
  - For each restart `r` in `0..restarts` (default `restarts = 3`), each coordinate $p_j$ is drawn as an exact rational $lo_j + (hi_j - lo_j) \cdot \frac{k}{100}$ with integer $k \in \{0, \dots, 100\}$, keeping initial coordinates strictly inside $B$ with bounded denominators.
  - When an explicit `--start p1=v1,...` is provided (validated inside $B$), restart `0` starts at `--start` and restarts `1..restarts` are drawn from `seed`.

### 3.2 Exact Step Rule, Termination, and Certificate

For each restart starting at $p^{(0)} \in B$:

1. Evaluate $p^{(0)}$ on the labeled corpus via `evaluate_witness_on_records` (exact `eval_point` parity with `calibrate`). When `constraints.min_margin.is_none()`, initial feasibility is `metrics_feasible`; when `constraints.min_margin.is_some()`, feasibility is established by the first feasible line interval satisfying `margin >= min_margin`.
2. Repeat for up to `max_iters` full cycles (default `50`, ceiling `1000`) through the fixed direction list $d_0, \dots, d_{M-1}$:
   - Compute exact box bounds `[t_lo, t_hi] = box_line_bounds(&p, &d_k, &bounds)?`.
   - Run the exact standalone line search `tune_line(graph, &p, &d_k, t_lo, t_hi, ...)`.
   - Record the direction check at `p`.
   - **Strict acceptance rule:** Accept step $p \leftarrow p' = p + t^* d_k$ (`t* = best.witness`) if and only if `best` is `Some(b)` and either:
     - the current iterate is not yet feasible, or
     - `compare_objective_1d(b, current, objective) == Ordering::Less` (strict improvement in the exact rational objective).
   - If accepted: record a `DescentStep` (storing `from`, `to`, `direction`, `t_lo`, `t_hi`, `t_star`, `interval`, and before/after metrics) and reset `consecutive_no_improve = 0` and clear cached final-point checks.
   - If not accepted: increment `consecutive_no_improve += 1` and store the `DirectionCheck` for `d_k`.
   - **Stopping conditions:**
     - If `consecutive_no_improve == M` and current iterate is feasible: every direction $d_0, \dots, d_{M-1}$ was freshly verified at the exact final point $p^*$ with `improves_objective == false`. Stop with `status = "certified_directional_optimum"`, `certified = true`.
     - If `consecutive_no_improve == M` and current iterate is still infeasible (no direction from $p^{(0)}$ found any feasible interval): stop with `status = "infeasible"`, `certified = false`.
     - If `max_iters` cycles finish without completing a full non-improving pass: stop with `status = "max_iters_reached"`, `certified = false` (honest uncertified stop).
3. **Why cycling is impossible:** Every accepted step after establishing feasibility strictly improves the exact rational objective value over a finite corpus of $R$ records. Because confusion tuples $(tp, fp, tn, fn)$ range over a finite set of size at most $(R+1)^4$, strictly improving steps terminate finitely. Because each step calls `tune_line` directly at `step.from` with `box_line_bounds`, every step equals a standalone line search by construction.
4. **Best restart selection:** Across all restarts, rank deterministically by: feasible over infeasible, better exact objective (`compare_objective_1d`), certified over uncertified, fewer FP, more TP, then lower restart index.

## 4. Documented Limit (M9.3)

Every `DescentReport` (both `--json` and text output) carries the explicit scope label:

> `optimal along the searched directions (not a global optimum over >2 parameters)`

`docs/user/limitations.md` and `docs/user/concepts.md` state explicitly that:
- Every 1D sweep (single parameter or multi-parameter rational direction) and every 2D slice is exact.
- A global optimum over more than two parameters is not claimed because exact hyperplane arrangements scale as $O(n^d)$ in the number of parameters $d$; `descent` certifies directional optimality along the searched directions only.

## 5. Interfaces and Verification Plan

- **Core (`crates/graphula-core`):** `discretize_line`, `box_line_bounds`, `tune_line`, `TuneLineReport`, `descent`, `DescentConfig`, `DescentReport`, `DESCENT_SCOPE_LABEL`.
- **CLI (`crates/graphula-cli`):** `--direction` / `--origin` on `graphula tune`; new `graphula descent` subcommand (exit `0` feasible, `2` infeasible, `1` error).
- **FFI & Bindings:** `graphula_tune_line_json` and `graphula_descent_json` in `crates/graphula-ffi` (C ABI + `wasm32`) and `crates/graphula-ffi/include/graphula.h`; Go SDK (`bindings/go/`) `TuneLine` and `Descent` (`CGO_ENABLED=0`); Python (`bindings/python/graphula.py`) `tune_line` and `descent`.
- **Differential & Acceptance Gates:**
  - `cargo test -p graphula-core --test differential_tune` (M9.1-a1): proves coordinate-direction parity against `tune_1d`, P10/P11 agreement on seeded multi-parameter directions, and `NonAffineSweep` refusal on bilinear products.
  - `fixtures/multi-signal-scoring.json` + `fixtures/multi-signal-scoring-labeled.jsonl`: clean-room 4-parameter synthetic policy fixture (`weight_a`, `weight_b`, `weight_c`, `alert_threshold`).
  - `hack/acceptance/m9.sh` (M9.2-a1 & M9.3-a1): proves on the 4-parameter pack that every descent step equals a standalone `tune --direction` line search, that the directional optimality certificate holds at the final point via independent re-evaluation of every searched direction, that identical seeds produce byte-for-byte identical paths, and that the documented scope label appears in the descent report and in both `docs/user/limitations.md` and `docs/user/concepts.md`.
