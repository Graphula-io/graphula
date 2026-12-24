# Mode Playbook: When to Use Which Command

Graphula solves **exact policy and rule-geometry problems** over structured numerical and categorical inputs. It does not replace ML or LLMs for turning raw unstructured text, audio, or images into features — instead, it sits directly downstream of feature extraction or LLM scoring to give exact, rational, fail-closed answers with zero floating-point drift and zero grid search.

Use this playbook to pick the right mode for your problem.

## Problem → Mode Matrix

| Problem you are trying to solve | Command | Why this mode |
|---|---|---|
| **Audit one decision and explain why it fired** | `explain` | Emits active rule citations, stability tier (`LOCKED BY POLICY OVERRIDE`, `BORDERLINE`, `MODERATE MARGIN`, `STABLE`), and closest tipping point. |
| **Find which signals actually matter right now** | `rank-axes` | Computes exact 1D boundary clearance and normalized margin on every input axis so callers know which feature to inspect or refine first. |
| **Carve an entire 1D or 2D policy map up front** | `atlas`, `atlas2d`, `cliffs` | Partitions a 1D or 2D domain into exact `i128` intervals or convex polygons and lists every discontinuity/cliff. |
| **Get exact N-D local cell clearance without precompiling a full grid** | `local-cell` | Evaluates one point across arbitrary axes (`--axes a,b,c,...`) and returns the exact linear half-space polytope around it, plus optional `--step-wall N` neighbor traversal. |
| **Find the smallest change that flips a verdict** | `flip`, `flip2d` | Computes exact L1 / weighted-L1 counterfactual projections (`--step 1` returns a verified integer step inside the target regime). |
| **Optimize a score or budget subject to policy constraints** | `optimize`, `optimize2d` | Maximizes or minimizes a graph node over exact regions satisfying `--where` constraints — never misses narrow non-convex peaks. |
| **Measure blast radius before shipping a `v1 -> v2` rule change** | `batch --compare`, `diff`, `transition` | Quantifies exact per-row verdict flips and continuous region shifts between two graphs. |
| **Audit missing / defaulted fields without silent fallbacks** | `omissions` | Flags records where missing inputs were silently defaulted vs. explicitly handled by 3-valued `unresolved` / `outside_scope` gates. |
| **Tune thresholds or feature weights against labeled examples** | `calibrate`, `tune`, `tune2d` | Attributes false positives/negatives to exact rule branches and finds optimal continuous thresholds/weights with proven box margins. |
| **Verify or reverse-engineer an external black-box oracle** | `verify`, `probe` | Cross-checks a `graphula/v1` graph against an external witness process or recursively probes exact jump boundaries. |

> **Need fast query-time lookup, coarse-tier gating (`tier-eval`), conformal uncertainty calibration (`calibrate` / `convex-query`), zero-LLM text extraction (`extract`), boundary-guided test mining (`mine-boundary`), or KV-cached `local-cell` evaluation (`molecule-eval`)?** Pair Graphula with [`graphula-lookup`](https://github.com/Graphula-io/graphula-lookup) (see its [Mode Playbook](https://github.com/Graphula-io/graphula-lookup/blob/main/docs/user/mode-playbook.md)).

## Verified Recipes (Clean-Room Fixtures)

All commands below run offline from the repository root after `cargo build --release -p graphula-cli`.

### 1. Multi-Axis Local Cell Without Precompiling an Atlas (`local-cell`)

When you have 3+ active axes and want exact linear half-space walls around the current point (for caching or checking whether small score jitter crosses any wall):

```sh
./target/release/graphula local-cell fixtures/web-categorization.json \
  --axes lexical_entropy,brand_similarity,script_obfuscation \
  --param lexical_entropy=65 \
  --param brand_similarity=40 \
  --param script_obfuscation=30 \
  --output action --compact --json
```

Use `--step-wall N` to walk across the `N`-th half-space wall into the adjacent regime.

### 2. Rank Which Features Sit Closest to a Cliff (`rank-axes`)

Before asking an agent or downstream pipeline to spend extra latency verifying features, rank every axis by exact normalized margin to its nearest cliff:

```sh
./target/release/graphula rank-axes fixtures/web-categorization.json \
  --output action --json
```

### 3. Exact Constrained Optimization Over Policy Regions (`optimize2d`)

Find the exact maximum of `risk_score` over `lexical_entropy × script_obfuscation` that still stays inside `action == allow`:

```sh
./target/release/graphula optimize2d fixtures/web-categorization.json \
  --axis-x lexical_entropy --min-x 0 --max-x 100 \
  --axis-y script_obfuscation --min-y 0 --max-y 100 \
  --maximize risk_score \
  --where "action == allow" --json
```

### 4. Exact Minimal-Perturbation Counterfactual (`flip2d`)

Compute the smallest weighted-L1 change across `brand_similarity × reputation_score` that moves a flagged page to `action == allow`, with a verified integer step (`--step 1`):

```sh
./target/release/graphula flip2d fixtures/web-categorization.json \
  --axis-x brand_similarity --min-x 0 --max-x 100 --at-x 60 \
  --axis-y reputation_score --min-y 0 --max-y 100 --at-y 20 \
  --param lexical_entropy=60 --param domain_age_days=10 --param script_obfuscation=35 \
  --step 1 --target "action==allow" --output risk_score --output content_category --json
```

### 5. Pre-Rollout Blast-Radius Diff (`batch --compare`)

Compare `v1` and `v2` graphs on a JSONL corpus and emit only rows whose verdict changed:

```sh
./target/release/graphula batch fixtures/web-categorization.json \
  --compare fixtures/web-categorization-v2.json \
  --input fixtures/web-categorization-sample.jsonl \
  --output action --drifted-only --json
```

## Choosing Between `graphula` and `graphula-lookup`

- **Use `graphula`** to author, validate, explain, optimize, tune, diff, and symbolically slice `graphula/v1` formula graphs — or to extract exact N-D `local-cell` polytopes.
- **Use `graphula-lookup`** when you need high-throughput query-time indexing (`locate`, `cond3d-locate`, `multi-locate`), uncertainty-aware agent/LLM escalation (`tier-eval`, `box-query`, `cond3d-box`, `calibrate`, `convex-query`, `batch-eval`), zero-LLM structured extraction (`extract`), boundary test-case mining (`mine-boundary`), or `O(1)` cached N-D evaluation (`molecule-eval`).
