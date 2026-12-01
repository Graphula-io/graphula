# Formulaic Web Categorization with Graphula

Instead of routing every URL or webpage through slow, non-deterministic LLM prompts, **Graphula** lets you express categorization policies as **exact rational formula graphs** (`graphula/v1`) combining numeric feature signals, multi-label derived tags (`Set`), priority `first_match` category/action chains (`Sym`), and explicit 3-valued gating (`determined`, `unresolved`, `outsideScope`).

The bundled clean-room synthetic domain pack ships in:
- [fixtures/web-categorization.json](../../fixtures/web-categorization.json) (v1, 8 numeric signals, 4 discrete circumstances)
- [fixtures/web-categorization-v2.json](../../fixtures/web-categorization-v2.json) (v2, tightened brand-impersonation & warn thresholds)
- [fixtures/web-categorization-sample.jsonl](../../fixtures/web-categorization-sample.jsonl) (12 synthetic URL feature records)

## 1. Rank which signals sit closest to a category or action flip (`rank-axes`)

Given one borderline URL feature vector, Graphula sweeps all 8 signals simultaneously and ranks them by exact normalized distance to the nearest verdict flip:

```sh
cargo run -p graphula-cli -- rank-axes fixtures/web-categorization.json \
  --param lexical_entropy=60 --param domain_age_days=10 --param brand_similarity=60 \
  --param script_obfuscation=35 --param reputation_score=20 \
  --output risk_score --output content_category --output action
```

Under an active override (`--circumstance policy_override=blocklist`), cone-of-influence pruning collapses **all 8 signals** to `1` flat regime (`PRUNED / zero influence`), proving mathematically that no feature perturbation can override the policy rule.

## 2. Exact minimal-perturbation counterfactual with a verified actionable step (`flip2d --step 1`)

Find the shortest weighted-L1 change across `brand_similarity × reputation_score` that moves a borderline URL to `action == "allow"` — returning both the exact open-boundary infimum and the nearest verified integer step:

```sh
cargo run -p graphula-cli -- flip2d fixtures/web-categorization.json \
  --axis-x brand_similarity --min-x 0 --max-x 100 --at-x 60 \
  --axis-y reputation_score --min-y 0 --max-y 100 --at-y 20 \
  --param lexical_entropy=60 --param domain_age_days=10 --param script_obfuscation=35 \
  --step 1 --target "action==allow" --output risk_score --output content_category
```

## 3. Audit a rule-set rollout BEFORE shipping (`transition` + `batch --compare`)

Measure the **exact theoretical flip fraction** across the continuous feature space:

```sh
cargo run -p graphula-cli -- transition \
  fixtures/web-categorization.json fixtures/web-categorization-v2.json \
  --axis brand_similarity --min 0 --max 100 \
  --param lexical_entropy=60 --param domain_age_days=10 \
  --param script_obfuscation=35 --param reputation_score=20 \
  --output risk_score --output content_category --output action
```

Then run a deterministic corpus migration matrix on real JSONL feature vectors (rejecting floating-point literals fail-closed, preserving `unresolved` missing signals and `outsideScope` unsupported schemes):

```sh
cargo run -p graphula-cli -- batch fixtures/web-categorization.json \
  --input fixtures/web-categorization-sample.jsonl \
  --compare fixtures/web-categorization-v2.json \
  --output risk_score --output content_category --output action
```

## 4. Export an interactive 2D decision-polygon map with counterfactual arrow (`export-html`)

```sh
cargo run -p graphula-cli -- export-html fixtures/web-categorization.json \
  --axis-x brand_similarity --min-x 0 --max-x 100 \
  --axis-y reputation_score --min-y 0 --max-y 100 \
  --param lexical_entropy=60 --param domain_age_days=10 --param script_obfuscation=35 \
  --flip-at-x 60 --flip-at-y 20 --target "action==allow" --step 1 \
  --output action --output content_category \
  --out web-cat-2d-flip.html
```
