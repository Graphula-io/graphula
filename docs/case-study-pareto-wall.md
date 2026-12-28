# Case Study: Breaking a Threshold Pareto Frontier with Exact Margin and Held-Out Evidence

> **Reproduce offline:** Every figure below is generated from `fixtures/brand-impersonation.json` and the deterministic zero-float corpus generator `hack/generate_brand_corpus.py` (`--seed 20261206 --train 120 --held-out 80`), and every number is asserted mechanically by `hack/acceptance/m8.sh`. Interactive zero-CDN charts are also available at **[graphula-io.github.io/graphula](https://graphula-io.github.io/graphula/)**.

## The setup

`fixtures/brand-impersonation.json` scores candidate brand-impersonation pages from six bounded signals (visual similarity, lexical similarity, login-form score, domain age, certificate age, and hosting trust) with a verified-owner allowlist override and explicit `unresolved` / `outsideScope` gating for missing signals or unreachable pages.

To test calibration and tuning with out-of-sample evidence instead of a single in-sample fixture, generate a deterministic 120-record training split and an 80-record held-out split (pure integer JSONL, zero floats):

```sh
python3 -I -B hack/generate_brand_corpus.py \
  --seed 20261206 --train 120 --held-out 80 --out-dir /tmp/brand-corpus
```

---

## Step 1: Baseline calibration on train and held-out (`calibrate`)

Evaluate the default v1 policy (`impersonation_threshold = 60`, `visual_weight = 50`) on both splits:

```sh
cargo run --release -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --input /tmp/brand-corpus/train.jsonl --output verdict --positive impersonation

cargo run --release -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --input /tmp/brand-corpus/heldout.jsonl --output verdict --positive impersonation
```

| Split | Labeled | Determined (`unresolved`, `outsideScope`) | TP / FP / TN / FN | Precision | Recall | FPR | F1 |
|---|---:|---|---|---:|---:|---:|---:|
| Train | `120` | `114` (`3`, `3`) | `43 / 19 / 45 / 7` | `69.35% (43/62)` | `86.00% (0.86)` | `29.69% (0.296875)` | `76.79% (43/56)` |
| Held-out | `80` | `76` (`2`, `2`) | `30 / 12 / 32 / 2` | `71.43% (5/7)` | `93.75% (0.9375)` | `27.27% (3/11)` | `81.08% (30/37)` |

At the 50/50 similarity blend, lexical-lookalike benign sites (high `lexical_similarity`, low `visual_similarity`) cross `impersonation_threshold = 60` (`19` false positives on train, `12` on held-out), while stealth visual clones with low lexical similarity fall just under `60` (`7` false negatives on train, `2` on held-out).

---

## Step 2: Threshold tuning hits a Pareto frontier and fails 5-fold consensus (`tune`)

Sweep `impersonation_threshold ∈ [20, 95]` for maximum recall at zero false positives, while scoring the chosen witness on the 80-record held-out split and running 5-fold cross-validation:

```sh
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input /tmp/brand-corpus/train.jsonl \
  --held-out /tmp/brand-corpus/heldout.jsonl \
  --folds 5 \
  --param impersonation_threshold \
  --output verdict --positive impersonation \
  --objective recall --max-fpr 0
```

Graphula partitions `[20, 95]` into **82 exact constant-confusion intervals** and proves that sliding the threshold alone cannot fix the policy:

- **Optimal zero-FPR interval:** `impersonation_threshold ∈ (69.675, 70.725]`: width **`1.05`**, normalized box margin **`0.70% (0.007)`**, witness **`70.2`** (bounded by `left=[train-099]` and `right=[train-033]`).
- **Train counts:** `TP = 24`, `FP = 0`, `TN = 64`, `FN = 26` (`3 unresolved`, `3 outsideScope`); Recall **`48.00% (0.48)`**, F1 **`64.86% (24/37)`**.
- **Held-out counts (at witness `70.2`):** `TP = 17`, `FP = 0`, `TN = 44`, `FN = 15` (`2 unresolved`, `2 outsideScope`); Recall **`53.13% (0.53125)`**, F1 **`69.39% (34/49)`**, Accuracy **`80.26% (61/76)`**.
- **5-fold cross-validation:** Aggregate validation `TP = 23`, `FP = 1`, `TN = 63`, `FN = 27` (`Precision 95.83% (23/24)`, `Recall 46.00% (0.46)`, `FPR 1.56% (0.015625)`, `F1 62.16% (23/37)`). Fold 3 shifts to witness `68.4125` (margin `0.32%`) and leaks a false positive on validation. The **exact 5-fold consensus intersection is empty** (`empty: true`): no single threshold is optimal on all five folds.
- **Minimum-margin constraint:** Requiring `--min-margin 1/100` (`1%`) filters out `(69.675, 70.725]` and forces the solver to `(71.975, 74.625]` (margin `1.77% (53/3000)`), dropping recall further to `44.00% (0.44)` (`TP = 22`, `FN = 28`); requiring `--min-margin 1/10` (`10%`) makes zero-FPR threshold tuning **infeasible** (`best: null`, exit code `2`).

---

## Step 3: Sweeping `visual_weight` breaks the wall with wide margin and 5-fold consensus (`tune`)

Because every record's features are fixed during a weight sweep, `similarity_blend` stays strictly affine in `visual_weight ∈ [0, 100]`:

```sh
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input /tmp/brand-corpus/train.jsonl \
  --held-out /tmp/brand-corpus/heldout.jsonl \
  --folds 5 \
  --param visual_weight \
  --output verdict --positive impersonation \
  --objective f1
```

Graphula partitions `[0, 100]` into **40 exact constant-confusion intervals**:

- **Optimal interval:** `visual_weight ∈ (59500/803, 100]` (`≈ 74.10 .. 100`): width **`25.90` (`20800/803`)**, normalized box margin **`12.95% (104/803)`**, witness **`87.05` (`69900/803`)** (`left=[train-099]`, `right=[]`).
- **Train counts:** `TP = 50`, `FP = 0`, `TN = 64`, `FN = 0` (`3 unresolved`, `3 outsideScope`); Precision **`100.00% (1)`**, Recall **`100.00% (1)`**, FPR **`0.00% (0)`**, F1 **`100.00% (1)`**.
- **Held-out counts (at witness `69900/803`):** `TP = 32`, `FP = 0`, `TN = 44`, `FN = 0` (`2 unresolved`, `2 outsideScope`); Precision **`100.00% (1)`**, Recall **`100.00% (1)`**, FPR **`0.00% (0)`**, F1 **`100.00% (1)`**.
- **5-fold cross-validation:** `5/5` folds feasible; aggregate validation `TP = 50`, `FP = 0`, `TN = 64`, `FN = 0` (`F1 100.00% (1)`). The **exact 5-fold consensus interval is `(59500/803, 100]`** (`25.90%` of range, consensus witness `69900/803`, box margin `12.95% (104/803)`).

---

## Step 4: Joint 2D tuning, max-margin witness vs. centroid, and 2D 5-fold consensus (`tune2d`)

Sweep `impersonation_threshold ∈ [20, 95]` and `visual_weight ∈ [0, 100]` jointly (plane area `7500`) with held-out scoring and 5-fold exact polygon consensus:

```sh
cargo run --release -p graphula-cli -- tune2d fixtures/brand-impersonation.json \
  --input /tmp/brand-corpus/train.jsonl \
  --held-out /tmp/brand-corpus/heldout.jsonl \
  --folds 5 \
  --param-x impersonation_threshold --param-y visual_weight \
  --output verdict --positive impersonation \
  --objective f1
```

Observed exact 2D geometry and out-of-sample evidence:

- **Arrangement & dual walk:** `120` records -> **`84` separating lines** -> **`1458` exact convex polygons** in **`1458` regions** (`2825` shared cell edges, `2868` class changes applied, `0` point evaluations during counting, peak `82` active cells).
- **Optimal region `#R132` (`#C132`):** area **`271.76` (`56527/208`)**, **`3.62%` (`56527/1560000`)** of the 2D plane, bounded by four single-record borders: `train-032`, `train-026`, `train-099` (`negative->positive`), and `train-116` (`positive->negative`).
- **Max-margin witness vs. vertex centroid inside `#R132`:**
  - Vertex centroid (M5): `(56.26 (2925717/52000), 92.37 (26419/286))`: exact normalized box margin **`3.13%` (`1801/57575`)**.
  - Max-margin witness (M8): **`(59.97 (3171057/52880), 93.32 (123375/1322))`**: exact normalized box margin **`6.68%` (`353/5288`)**, more than **2.13×** the box margin of the centroid inside the same polygon.
- **Train counts:** `TP = 50`, `FP = 0`, `TN = 64`, `FN = 0` (`3 unresolved`, `3 outsideScope`), `F1 = 100.00% (1)`, `FPR = 0.00% (0)`.
- **Held-out counts (evaluated at max-margin witness `(3171057/52880, 123375/1322)`):** `TP = 32`, `FP = 0`, `TN = 44`, `FN = 0` (`2 unresolved`, `2 outsideScope`), `F1 = 100.00% (1)`, `FPR = 0.00% (0)`, matching `graphula calibrate` on `heldout.jsonl` at those exact parameter values.
- **5-fold cross-validation:** `5/5` folds feasible; aggregate validation `TP = 50`, `FP = 0`, `TN = 64`, `FN = 0` (`F1 = 100.00% (1)`). The **exact 5-fold 2D consensus intersection is `1` cell (`3.62%` / `56527/1560000` of the 2D plane)** with consensus witness `(3171057/52880, 123375/1322)` and exact box margin **`6.68%` (`353/5288`)**.
- **Minimum-margin constraint:** `--min-margin 1/20` (`5%`) keeps `#R132` feasible (exit `0`); `--max-fpr 0 --min-margin 1/10` (`10%`) and unconstrained `--min-margin 1/5` (`20%`) find no satisfying region (`best: null`, `best_region: null`, exit `2`).

---

## Summary across methods

| Policy / tuning method | Train TP / FP / TN / FN (F1) | Held-out TP / FP / TN / FN (F1) | Exact box margin | 5-fold exact consensus |
|---|---|---|---|---|
| Baseline v1 (`threshold=60, visual_weight=50`) | `43 / 19 / 45 / 7` (`76.79%`) | `30 / 12 / 32 / 2` (`81.08%`) | n/a | n/a |
| 1D `impersonation_threshold` (`--max-fpr 0`) | `24 / 0 / 64 / 26` (`64.86%`) | `17 / 0 / 44 / 15` (`69.39%`) | `0.70%` (`0.007`) | **Empty** (fold 3 drifts) |
| 1D `visual_weight` (`--objective f1`) | `50 / 0 / 64 / 0` (`100.00%`) | `32 / 0 / 44 / 0` (`100.00%`) | `12.95%` (`104/803`) | `(59500/803, 100]` (`25.90%` of range) |
| 2D `(impersonation_threshold, visual_weight)` | `50 / 0 / 64 / 0` (`100.00%`) | `32 / 0 / 44 / 0` (`100.00%`) | `6.68%` (`353/5288`) | `1` cell (`3.62%` of plane) |

## What makes this exact

1. **Exact normalized box margin (`margin.rs`):** For any point `p` inside a region `R`, the normalized box margin is the largest rational `m ∈ [0, 1/2]` whose centered axis-aligned box with half-widths proportional to the swept ranges fits inside `R`. Solved in exact `WideRational` arithmetic with zero floats and zero square roots, canceling interior phantom edges and T-junctions across merged multi-cell regions.
2. **Exact held-out parity (`validation.rs`):** `--held-out` evaluates every held-out record at the exact rational witness through `eval_point`, matching `graphula calibrate` identically while preserving `unresolved` and `outsideScope`.
3. **Exact k-fold consensus (`--folds k`):** Instead of averaging point estimates across folds, Graphula intersects the exact optimal interval sets (1D) or convex polygon sets (2D) across all `k` deterministic folds (`i % k`). An empty consensus immediately reveals fold instability, as on the 1D threshold Pareto frontier above.
