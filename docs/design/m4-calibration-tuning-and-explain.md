# M4 Design — Exact Corpus Calibration, Continuous 1D Parameter Tuning, Plain-English Explainability, and Ergonomic Python SDK

> Status: Proposed / In Progress, 2026-11-30. Covers Milestone M4 (`M4.1` + `M4.2`) in [docs/PHASES.md](../PHASES.md).

## 1. Motivation

`M0`–`M3` delivered exact 1D/2D structural discretization, constrained lever optimization, counterfactual flips with `--step` snapping, multi-signal sensitivity ranking (`rank-axes`), and unlabeled JSONL drift auditing (`batch`). When teams adopt Graphula for production rule engines — such as **formulaic brand-impersonation detection**, **web categorization**, **fraud/trust scoring**, or **policy eligibility cohorts** — four practical gaps remain:

1. **Ground-truth calibration & rule-level error forensics (`calibrate`):** Teams have labeled JSONL datasets (`expected` verdicts). Standard confusion matrices only report aggregate counts; Graphula can combine exact rational precision/recall/FPR/F1 with **branch-level FP/FN blame attribution** (which exact `branch_id` fires on false alarms) and **exact error-margin forensics** (using `rank_axes` on every misclassified record to separate *near-miss threshold errors* from *structural / override-locked errors*).
2. **Exact continuous 1D parameter & threshold tuning (`tune`):** Tuning a rule threshold or feature weight by grid search misses narrow optima and cannot guarantee safety margins. Because Graphula already extracts exact 1D rational regimes per record (`discretize_1d`), sweeping a bounded numeric parameter across a labeled corpus partitions `[lo, hi]` into **exact rational intervals where `(TP, FP, TN, FN)` are mathematically constant**, finding the exact global optimum (maximizing F1, recall under `FPR <= max_fpr`, accuracy, or minimizing weighted cost) together with its **stability width** and the exact records on its left/right flip boundaries.
3. **Plain-English decision explainability (`explain`):** Exact rationals and polyhedral notation are essential for auditors and downstream solvers, while operators and stakeholders need a one-command plain-English decision card explaining *what was decided*, *which rules fired*, *whether the decision is locked, stable, or borderline*, *which signal sits closest to flipping it*, and *the smallest actionable step to change the verdict*.
4. **Full C/WASM FFI parity & ergonomic Python `GraphBuilder` DSL:** Exposing `atlas2d`, `transition`, `batch`, `explain`, `calibrate`, `tune`, and `export_html` across `crates/graphula-ffi` (`include/graphula.h` + `wasm32`) and pairing them with a zero-dependency Python `GraphBuilder` DSL (rejecting raw Python `float` fail-closed while accepting `int`/`str`/`Decimal`/`Fraction`) eliminates hand-writing verbose JSON graphs in Python/cloud pipelines.

## 2. Exact Algorithms

### 2.1 Ground-Truth Calibration & Forensics (`calibrate_corpus`)
- **Input:** Labeled JSONL rows (`parse_labeled_jsonl`), each with `id`, `circumstances`, `params` (rejecting JSON floats fail-closed), and `expected` (`{ "<output_node>": "<sym_label>" }` or `{ "<output_node>": ["tag1", ...] }`).
- **Evaluation:** Evaluates every row once against `graph_a` (and `graph_b` when comparing).
- **Exact rational metrics (`CalibrateMetrics`):**
  - Coverage counts: `determined`, `unresolved`, `outside_scope`.
  - Full multiclass confusion matrix `expected -> predicted -> count`.
  - Exact `accuracy = correct / evaluated` (`Option<Rational>`, `None` if `evaluated == 0`).
  - Binary metrics for a target `--positive <label>` (matching `Sym(s) == positive` or `Set.contains(positive)`):
    - `tp`, `fp`, `tn`, `fn`
    - `precision = tp / (tp + fp)` (`None` if `tp + fp == 0`)
    - `recall = tp / (tp + fn)` (`None` if `tp + fn == 0`)
    - `fpr = fp / (fp + tn)` (`None` if `fp + tn == 0`)
    - `fnr = fn / (tp + fn)` (`None` if `tp + fn == 0`)
    - `f1 = 2*tp / (2*tp + fp + fn)` (`None` if `2*tp + fp + fn == 0`)
- **Branch Blame Forensics (`BranchBlame`):** For every `branch_id` activated by determined rows, tracks `(total, correct, fp, fn, incorrect)` sorted by `(fp desc, incorrect desc, branch_id asc)`.
- **Error Margin Forensics (`ErrorForensic`):** For every misclassified row (`FP`, `FN`, or wrong multiclass label), runs `rank_axes` across bounded parameters:
  - Classifies each error as `near_miss` (closest single-axis `label_flip` normalized margin `<= 1/10`), `reachable` (single-axis flip exists with margin `> 1/10`), or `structural_locked` (no single bounded axis flips the target output — e.g. policy override or multi-signal gap).
- **Comparison (`--compare <graph_b.json>`):** Tracks exact `fixed_ids` (wrong in A → right in B), `regressed_ids` (right in A → wrong in B), and side-by-side exact metrics for A and B.

### 2.2 Exact Continuous 1D Parameter Tuning (`tune_1d`)
Given `graph`, numeric parameter `axis ∈ [lo, hi]`, labeled corpus `records`, target `output` (`Sym` or `Set`), positive label `positive`, objective (`f1` | `cost` | `recall` | `precision` | `accuracy`), optional `fp_cost`/`fn_cost`, and optional exact constraints (`max_fpr`, `min_precision`, `min_recall`):

1. **Per-record exact discretization:** For each labeled record `i`, compute `discretize_1d(graph, axis, lo, hi, &rec.state, &[output])` (overriding `rec.state.params` to exclude `axis`). Map each regime `r` to a discrete record verdict `PredClass ∈ { Positive, Negative, Unresolved, OutsideScope }`.
2. **Exact breakpoint event line:** Collect the sorted deduplicated set of all rational endpoints `e_0 < e_1 < ... < e_K` (`lo`, `hi`, and every `r.interval.lo`/`r.interval.hi` across all records).
3. **Elementary cells (preserving exact open/closed boundaries):** Form the exact `2*K + 1` alternating partition:
   - Point cells `[e_k, e_k]` for `k = 0..=K`
   - Open interval cells `(e_k, e_{k+1})` for `k = 0..K`
   Walk one monotone cursor per record across the elementary cells to compute exact `(tp, fp, tn, fn, unresolved, outside_scope)` on every cell in `O(N * K)` time.
4. **Canonical merging:** Merge adjacent elementary cells that carry identical `(tp, fp, tn, fn, unresolved, outside_scope)` counts into maximal exact intervals (`[a, b]`, `(a, b]`, `[a, b)`, `(a, b)`, `[a, a]`). Preserve the exact IDs of records whose classification changes across each boundary (`left_flip_ids`, `right_flip_ids`).
5. **Exact feasible optimization:** Filter intervals satisfying `max_fpr`, `min_precision`, and `min_recall`. An interval whose rate is undefined, because its denominator is zero, meets `max_fpr` and fails `min_precision` and `min_recall`. Maximize exact objective (`f1`, `recall`, `precision`, `accuracy`) or minimize `fp_cost * fp + fn_cost * fn`. Deterministic tie-breaking:
   1. Wider stability width (`hi - lo` desc) — prefers the safest interior threshold margin
   2. Lower `fp` (asc)
   3. Higher `tp` (desc)
   4. Lower `lo` (asc)
6. **Witness selection:** For the winning interval `I`, select the exact interior midpoint `(I.lo + I.hi) / 2` (or `I.lo` for a point interval). This point is strictly inside `I` regardless of open/closed endpoints and maximizes symmetric margin `(I.hi - I.lo) / 2` to the nearest flip boundary.
7. **Exact Pareto frontier:** Extract the non-dominated operating intervals minimizing `fpr` and maximizing `recall` (sorted by `fpr asc, recall desc`), plus optional zero-CDN HTML+SVG step-curve export (`render_tune_html`).

> **Note:** Because any off-axis parameter is constant for a single record, `tune_1d` works identically for **decision thresholds** (`score >= threshold`) AND **linear feature weights** (`w * s1 + (100 - w) * s2`), since both remain strictly affine along the swept parameter!

### 2.3 Plain-English Decision Explainability (`explain_point`)
Given `graph`, `state`, optional `outputs`, optional `--target` constraints, and optional `--step`:
1. Evaluates `eval_point` and collects node `description` metadata + active `citations` + `active_branches`.
2. Runs `rank_axes` across all bounded numeric parameters.
3. Classifies stability:
   - `locked_by_override` if all bounded numeric axes are `pruned_zero_influence`
   - `borderline` if nearest `label_flip` normalized margin `<= 1/10`
   - `moderate` if nearest `label_flip` normalized margin `<= 1/4`
   - `stable` otherwise
4. Emits deterministic, structured plain-English narrative bullets (`headline`, `decision_summary`, `stability_summary`, `closest_tipping_point`, `active_rule_notes`, and optional `actionable_recommendation` computed via single-axis `flip_1d` across all bounded axes when `--target` is provided).

## 3. FFI & Ergonomic Python SDK (`M4.2`)
- Extend `crates/graphula-ffi` (`include/graphula.h`, native `cdylib`/`staticlib`, `wasm32`) with:
  - `graphula_atlas2d_json`
  - `graphula_transition_json`
  - `graphula_batch_json`
  - `graphula_explain_json`
  - `graphula_calibrate_json`
  - `graphula_tune_json`
  - `graphula_export_html_json`
- Extend `bindings/python/graphula.py` (stdlib-only) with:
  - Full wrappers for every FFI function, normalizing `int`, `str`, `decimal.Decimal`, and `fractions.Fraction` to exact decimal/rational strings while raising `TypeError` fail-closed on raw Python `float`.
  - Zero-dependency `GraphBuilder` + `Expr` + `Cond` DSL supporting exact arithmetic (`+`, `-`, `*`), comparisons (`<`, `<=`, `==`, `>=`, `>`), boolean combinators (`&`, `|`, `~`), `when`, `first_match`, `tag_if`, `set_union`, `set_diff`, `min`, `max`, `clamp`, `brackets`, `linear_phaseout`, `unresolved`, and `outside_scope`.

## 4. Clean-Room Brand-Impersonation Detection Pack
- `fixtures/brand-impersonation.json`, `fixtures/brand-impersonation-v2.json`, `fixtures/brand-impersonation-labeled.jsonl`, and `docs/user/brand-detection.md` provide a strictly synthetic, clean-room 6-signal + 2-tunable-parameter brand lookalike / impersonation detection pack (zero real brand names or proprietary rules) proving `explain`, `calibrate`, `tune` (both threshold AND weight tuning), `flip2d --step 1`, `tune --html`, and Python `GraphBuilder` end-to-end under `hack/acceptance/m4.sh`.
