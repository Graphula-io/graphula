# Formulaic Brand-Impersonation Detection & Exact Tuning

When teams build brand-lookalike or phishing-detection rules, two headaches appear immediately:
1. **Unexplainable false alarms:** Why did a legitimate fan blog or partner page get flagged, and which rule branch caused it?
2. **Brittle threshold guesswork:** Sliding an alert threshold up or down via grid search misses narrow optima — or hides the fact that *re-weighting two signals* eliminates false positives altogether.

**Graphula** solves both without floats or brute-force grids using the clean-room synthetic pack:
- [fixtures/brand-impersonation.json](../../fixtures/brand-impersonation.json) — v1 graph (6 candidate signals, tunable `visual_weight` & `impersonation_threshold`, derived warning tags, allowlist override pruning, and 3-valued `unresolved`/`outsideScope` gating)
- [fixtures/brand-impersonation-v2.json](../../fixtures/brand-impersonation-v2.json) — v2 graph applying the Graphula-discovered `visual_weight = 85`
- [fixtures/brand-impersonation-labeled.jsonl](../../fixtures/brand-impersonation-labeled.jsonl) — 20 labeled synthetic candidate records

## 1. Plain-English decision card (`explain`)

Inspect why a single borderline candidate (`cand-09`: high lexical match `86`, low visual match `44`) triggered an alert and the smallest actionable change to clear it:

```sh
cargo run -p graphula-cli -- explain fixtures/brand-impersonation.json \
  --param visual_similarity=44 --param lexical_similarity=86 \
  --param login_form_score=72 --param domain_age_days=45 \
  --param cert_age_days=12 --param hosting_trust=15 \
  --output composite_risk --output verdict \
  --target "verdict==benign" --step 1
```

Under `--circumstance allowlist_status=verified_owner`, Graphula reports `LOCKED BY POLICY OVERRIDE` — mathematically proving every numeric signal has zero influence.

## 2. Calibrate against ground truth with branch blame & error forensics (`calibrate`)

```sh
cargo run -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --output verdict --positive impersonation
```

Graphula reports exact rational metrics (`TP=8, FP=1, TN=9, FN=0`, `Precision=88.89%`, `Recall=100%`, `FPR=10%`, `1 unresolved`, `1 outsideScope`), flags `verdict:impersonation_cut` in the branch blame table, and classifies `cand-09` as a `near_miss` false positive.

## 3. Exact continuous tuning: threshold Pareto frontier vs. weight breakthrough (`tune`)

First, sweep `impersonation_threshold ∈ [20, 95]` continuously (zero grid search):

```sh
cargo run -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param impersonation_threshold \
  --output verdict --positive impersonation \
  --objective recall --max-fpr 0 \
  --html tune-threshold.html
```

Graphula proves a **hard Pareto frontier** at default `visual_weight = 50`:
- Zero false alarms (`FPR = 0%`) occurs on `(64.75, 67.6]` (`witness = 66.175`), dropping recall to `87.5%` (misses `cand-08`).
- Full recall (`100%`) occurs on `(59.1, 61.2]` (`witness = 60.15`), paying `10% FPR` (`cand-09`).

Now sweep the formula's **feature weight** `visual_weight ∈ [0, 100]` on the exact same dataset:

```sh
cargo run -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param visual_weight \
  --output verdict --positive impersonation \
  --objective f1 \
  --html tune-weight.html
```

Graphula discovers the exact rational boundary **`(16300/231, 100]`** (`> 70.56%`, safety width `29.44`, optimal witness `85.28`): shifting weight toward visual similarity eliminates the false positive while keeping **100% Recall, 100% Precision, 0% FPR, F1 = 100%**.

Verify v1 → v2 directly before shipping:

```sh
cargo run -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --compare fixtures/brand-impersonation-v2.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --output verdict --positive impersonation
```

## 4. Author & tune directly from Python (zero pip dependencies)

Build `libgraphula_ffi` once (`cargo build -p graphula-ffi`), then import `bindings/python/graphula.py`:

```python
from fractions import Fraction
from graphula import GraphBuilder, GraphulaFFI, sym, first_match, circumstance_eq

g = GraphBuilder("my-brand-rules", "Brand Lookalike Rules")
vis = g.param("visual_sim", min=0, max=100, default=50)
lex = g.param("lexical_sim", min=0, max=100, default=50)
w   = g.param("visual_weight", min=0, max=100, default=50)
cut = g.param("cutoff", min=20, max=90, default=65)
g.circumstance("allowlist", ["none", "owner"], default="none")

blend = g.node("blend", Fraction(1, 100) * (w * vis + (100 - w) * lex))
g.node("verdict", first_match([
    ("owner", circumstance_eq("allowlist", "owner"), sym("benign")),
    ("alert", blend >= cut, sym("impersonation")),
], sym("benign"), label="verdict"))

ffi = GraphulaFFI()
assert ffi.validate(g)["ok"] is True

# Calibrate, tune weights continuously, and render zero-CDN HTML in-process:
tuned = ffi.tune(g, axis="visual_weight", output="verdict", positive="impersonation", records=labeled_rows)
print(tuned["best"]["interval"], tuned["best"]["witness"], tuned["best"]["f1"])
```

Raw Python `float` values are rejected fail-closed (`TypeError`); pass `int`, `str`, `Decimal`, or `Fraction`.
