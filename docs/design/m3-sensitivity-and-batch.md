# M3 Design — Multi-Signal Sensitivity Radar, Batch Policy Auditing, Attained Counterfactuals, and Visual Curve Exports

> Status: Implemented, 2026-11-30. Covers Milestone M3 (`M3.1` + `M3.2`) in [docs/PHASES.md](../PHASES.md).

## 1. Motivation

`M0`–`M2` established exact 1D/2D discretization, optimization, counterfactual flips, multi-period transitions, and FFI bindings. Real-world adoption — especially **formulaic web/content categorization** replacing opaque LLM prompts and multi-lever financial modeling — requires four practical capabilities:

1. **Multi-signal sensitivity ranking (`rank-axes`):** When a graph has 8–20 numeric signals (URL entropy, domain age, brand similarity, obfuscation, commerce/editorial ratios, reputation), operators need Graphula to sweep *every* declared axis automatically, report exact local slopes, exact distances to the nearest `label_flip`/`cliff`/`tag_flip`, normalized flip margins (`distance / (max - min)`), and mathematically pruned zero-influence axes.
2. **Actionable discrete counterfactuals (`--step <val>`):** An exact open-boundary infimum (e.g., `anomaly_score < 840/13` for `verdict == "allow"`) is mathematically rigorous (`attained: false`), but operators also need the nearest **point-verified** discrete step that actually triggers the target class (`anomaly_score = 64` at `--step 1` → verified `verdict == "allow"`).
3. **Deterministic high-throughput batch evaluation & policy migration diffs (`batch [--compare v2.json]`):** Evaluate JSONL feature corpora deterministically in one pass with zero per-record graph re-parsing, and compare rule-set v1 vs v2 to produce exact category transition matrices, drifted record IDs, and max numeric drift alongside continuous `transition` flip fractions.
4. **Human-readable CLI decimals & visual SVG curve/arrow exports:** Preserve exact rational strings in `--json` while formatting non-terminating fractions as `3785.23 (exact: 83275/22)` in human output, plotting true piecewise-linear curves with cliff jump markers in 1D `export-html`, and overlaying counterfactual perturbation arrows on 2D convex-polygon SVGs.

## 2. Exact Algorithms

### 2.1 Actionable Step Snapping (`ActionableFlip1D`, `ActionableFlip2D`)
- **1D:** Given a feasible interval `I = (lo, hi)` (open/closed) and positive exact rational `step`:
  - If `start_at ∈ I` and already satisfies targets, return `start_at` (`delta = 0`).
  - Moving up from `start_at <= lo`: pick smallest `k * step` that lies in `I` (`ceil(lo/step)` if `lo_inc`, else `floor(lo/step) + 1`), verify `cand <= hi` (`< hi` if `!hi_inc`), and verify via `eval_point`.
  - Moving down from `start_at >= hi`: pick largest `k * step` in `I` (`floor(hi/step)` if `hi_inc`, else `ceil(hi/step) - 1`), verify `cand >= lo` (`> lo` if `!lo_inc`), and verify via `eval_point`.
- **2D:** Given exact weighted-L1 optimum `(px, py)` and positive `step`:
  - Generate exact grid lattice points around `(px, py)` (radius 2 multiples of `step` in X and Y, plus pure X-only and Y-only grid steps along `y = y0` and `x = x0`) clamped to `[x_lo, x_hi] × [y_lo, y_hi]`.
  - Keep only points independently verified by `eval_point` to satisfy **every** target constraint, and select the exact minimum weighted-L1 candidate (tie-breaking deterministically by `(x, y)`).

### 2.2 Multi-Axis Sensitivity Radar (`rank_axes`)
- For each parameter `p` with declared `[min, max]` (`min < max`):
  - Run `discretize_1d` over `p ∈ [min, max]` with all other parameters fixed at `state` (defaulting to declared `param.default`).
  - Extract exact local slope for each numeric output at `at_val`, exact nearest lower/upper boundaries, exact nearest `LabelFlip`/`Cliff` distance, and normalized margin `dist / (max - min)`.
  - Classify an axis as `pruned_zero_influence = true` iff `regimes.len() == 1` and every numeric output has slope `0`.
  - Sort active axes by `(has_label_flip desc, normalized_label_flip_margin asc, normalized_any_boundary_margin asc, max_abs_slope desc, name asc)`.

### 2.3 Batch Corpus Evaluation & Drift Audit (`batch_eval`)
- Parse JSONL lines strictly via `graphula_ir::parse_json` (rejecting floating-point JSON literals fail-closed).
- Evaluate every record through `eval_point` once (or twice when comparing against `graph_b`), accumulating:
  - Per-output categorical distributions (`counts_a`, `counts_b`)
  - Exact transition matrix `(from_val -> to_val) -> count`
  - Per-record drift records (only records whose outputs changed between `graph_a` and `graph_b`)
  - Exact max `|Δnum|` witness across the corpus.

## 3. Clean-Room Web Categorization Domain Pack
- `fixtures/web-categorization.json` and `fixtures/web-categorization-v2.json` provide a strictly synthetic, domain-agnostic 8-signal formulaic web-page classification graph (`risk_score`, `signals`, `content_category`, `action`) plus `fixtures/web-categorization-sample.jsonl` proving zero-LLM deterministic classification, sensitivity attribution, counterfactual flips, and v1→v2 policy drift auditing.
