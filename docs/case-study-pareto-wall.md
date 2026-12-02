# Case Study: Breaking a Threshold Pareto Wall with Exact Continuous Weight Tuning

> **Interactive charts:** Open the live zero-CDN step curves from this walkthrough at **[graphula-io.github.io/graphula](https://graphula-io.github.io/graphula/)** (Tabs 01 & 02), or reproduce every number offline with `cargo run --release -p graphula-cli`.

## The problem every policy & classifier team hits

You ship a clean, interpretable rule graph for brand-impersonation detection (`fixtures/brand-impersonation.json`). It combines six signals — visual similarity, lexical similarity, login-form score, domain age, certificate age, and hosting trust — with a verified-owner allowlist override and explicit `unresolved` / `outsideScope` gating for missing signals or unreachable pages.

Then a legitimate site gets flagged as `impersonation`.

The standard playbook is to slide the alert threshold up on a grid (`60, 62, 64, 66...`) until the false positive disappears. Here is what happens when you inspect the rules **geometrically** instead of guessing on a grid.

---

## Step 1 — Pinpoint the false alarm and its blame branch (`calibrate`)

Run Graphula's ground-truth calibration against the 20 synthetic labeled candidates (`fixtures/brand-impersonation-labeled.jsonl`):

```sh
cargo run --release -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --output verdict --positive impersonation
```

Observed exact rational metrics:
- **18 determined** (`1 unresolved` on `cand-19`, `1 outsideScope` on `cand-20` — preserved explicitly instead of silently coerced to zero)
- **Confusion matrix:** `TP = 8`, `FP = 1`, `TN = 9`, `FN = 0`
- **Precision:** `88.89% (8/9)` · **Recall:** `100.00% (1)` · **FPR:** `10.00% (0.1)` · **F1:** `94.12% (16/17)`
- **Branch blame & error forensics:** `verdict:impersonation_cut` accounts for the sole false positive — **`cand-09`**, classified as a **`near_miss`** (`composite_risk = 64.75`, closest single-signal tipping point `cert_age_days` by `+2`, `0.55%` of range).

Inspecting `cand-09` reveals why it slipped over the line: it looks textually similar (`lexical_similarity = 86`) like a fan blog or partner subdomain, but looks completely different visually (`visual_similarity = 44`). At the default 50/50 blend (`visual_weight = 50`), the lexical score drags the blended score above the alert cutoff.

---

## Step 2 — Prove that sliding the threshold hits a hard Pareto wall (`tune`)

Before touching the formula, test whether **any** value of `impersonation_threshold ∈ [20, 95]` can drop false positives to zero without hurting recall:

```sh
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param impersonation_threshold \
  --output verdict --positive impersonation \
  --objective recall --max-fpr 0 \
  --html tune-threshold-wall.html
```

Instead of sampling 100 grid points, Graphula solves the exact rational flip point of every record and partitions `[20, 95]` into **12 exact constant-confusion intervals**:

```text
OPTIMAL INTERVAL: impersonation_threshold ∈ (64.75, 67.6]  (width 2.85, witness 66.175)
  Counts: TP=7 FP=0 TN=10 FN=1 (unresolved=1, outsideScope=1)
  Metrics: Precision=100.00% (1) | Recall=87.50% (0.875) | FPR=0.00% (0) | F1=93.33% (14/15)
  Boundary records: left=[cand-09] | right=[cand-06]

Exact (FPR, Recall) Pareto frontier:
  - (64.75, 67.6]   witness=66.175  FPR=0.00%  Recall=87.50%  Precision=100.00%
  - (59.1, 61.2]    witness=60.15   FPR=10.00% Recall=100.00% Precision=88.89%
```

**The finding:** No grid resolution can fix this. Raising the threshold past `64.75` clears `cand-09`, but by the time you clear `cand-09`, you have already lost a real impersonation case (`Recall` drops from `100%` to `87.5%`). Threshold tuning is **provably stuck on a 2-point Pareto wall**.

---

## Step 3 — Sweep the signal blend weight continuously (`tune`)

Because Graphula treats **any** affine parameter in the formula graph — including a feature weight multiplied by a record's fixed feature value — as an exact continuous sweep axis, we sweep `visual_weight ∈ [0, 100]` on the exact same dataset:

```sh
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param visual_weight \
  --output verdict --positive impersonation \
  --objective f1 \
  --html tune-weight-breakthrough.html
```

Graphula partitions the entire continuous `[0, 100]` weight range into **4 exact constant-confusion intervals**:

| Exact `visual_weight` interval | Width | TP / FP / TN / FN | Precision | Recall | FPR | F1 | Boundary flips |
|---|---:|---|---:|---:|---:|---:|---|
| `[0, 450/11)` (`0 .. 40.91`) | `40.91` | `7 / 2 / 8 / 1` | `77.78%` | `87.50%` | `20.00%` | `82.35%` | right: `cand-08` |
| `[450/11, 5600/121]` (`40.91 .. 46.28`) | `5.37` | `8 / 2 / 8 / 0` | `80.00%` | `100.00%` | `20.00%` | `88.89%` | left: `cand-08`, right: `cand-10` |
| `(5600/121, 16300/231]` (`46.28 .. 70.56`) | `24.28` | `8 / 1 / 9 / 0` | `88.89%` | `100.00%` | `10.00%` | `94.12%` | left: `cand-10`, right: `cand-09` |
| **`(16300/231, 100]`** (`70.56 .. 100`) | **`29.44`** | **`8 / 0 / 10 / 0`** | **`100.00%`** | **`100.00%`** | **`0.00%`** | **`100.00%`** | **left: `cand-09`** |

**The breakthrough:** Shifting weight toward visual similarity above the exact rational boundary **`16300/231` (`≈ 70.56%`)** breaks the Pareto wall completely. Better yet, Graphula proves a **safety margin of `29.44` percentage points** (`(16300/231, 100]`), recommending the centered witness **`85.28` (`19700/231`)** instead of hugging the brittle `70.56` knife-edge.

---

## Step 4 — Verify v1 → v2 before shipping (`calibrate --compare`)

Applying `visual_weight = 85` in `fixtures/brand-impersonation-v2.json` and diffing v1 against v2 confirms zero regressions:

```sh
cargo run --release -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --compare fixtures/brand-impersonation-v2.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --output verdict --positive impersonation
```

```text
Comparison summary:
  Accuracy delta: 5.56%
  FP delta: -1 | FN delta: +0
  Fixed (1): cand-09
  Regressed (0): none
```

`cand-19` (`unresolved`) and `cand-20` (`outsideScope`) remain strictly unchanged — proving the weight update didn't disturb scope or missing-signal gating.

---

## Step 5 — Optimize threshold & weight jointly in 2D (`tune2d`)

Instead of sweeping one axis at a time, Graphula's `tune2d` partitions the full 2D `(impersonation_threshold, visual_weight)` plane (`[20, 95] × [0, 100]`, area `7500`) into an exact convex-polygon arrangement:

```sh
cargo run --release -p graphula-cli -- tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold --param-y visual_weight \
  --output verdict --positive impersonation \
  --objective f1 --html tune2d-heatmap.html
```

```text
Evaluated 20 labeled records (0 skipped) -> 11 separating lines -> 22 exact convex polygons (total area 7500)

OPTIMAL POLYGON #C5: centroid witness (impersonation_threshold=61.16 (exact: 3364/55), visual_weight=86.59 (exact: 94300/1089))
  Polygon area: 293.61 (exact: 106580/363) (3.91% of 2D plane) | Full optimal plateau: 3.91% (1 polygon)
  Counts: TP=8 FP=0 TN=10 FN=0 (unresolved=1, outsideScope=1)
  Metrics: Precision=100.00% (1) | Recall=100.00% (1) | FPR=0.00% (0) | F1=100.00% (1) | Cost=0
```

**Why this matters:** Only **`3.91%`** of the 2D `(threshold, weight)` plane achieves `100% F1 / 0% FPR`. A coarse grid easily misses or clips the boundary of polygon `#C5`; Graphula constructs the exact 22-polygon arrangement and places you at its exact rational centroid `(3364/55, 94300/1089)`.

---

## How it works under the hood

1. **Per-record exact discretization:** For each labeled record, every other input is held fixed, turning the formula DAG into a 1D piecewise-affine function of the swept parameter (threshold or feature weight). Multiplying an active weight `w` by a fixed record feature `vis = 44` stays strictly affine (`44·w`), while nonlinear products along swept axes fail closed (`NonAffineSweep`).
2. **Exact rational event line:** Collecting every record's open/closed label-flip breakpoints onto a single sorted rational event line (`i128` checked numerator/denominator — zero IEEE-754 rounding) yields the exact minimal set of constant-confusion intervals in one sweep.
3. **Safety-width witness selection:** Among tied optimal intervals, Graphula maximizes interval width and picks the exact rational midpoint (`19700/231 ≈ 85.28`), guarding against brittle overfit thresholds.
