# Formulaic B2B SaaS Tiered Pricing with Graphula

B2B SaaS billing schedules combine progressive usage tiers, linear seat pricing, regional hosting factors, volume-seat credit cliffs, and hard plan capacity caps. **Graphula** models these rules as an exact rational formula graph (`graphula/v1`) in [fixtures/saas-tiered-pricing.json](../../fixtures/saas-tiered-pricing.json) so pricing, plan selection, and capacity gating can be audited without floating-point rounding or brute-force grid search.

## Model overview

- **Numeric parameters (`params`):**
  - `api_calls_k` (`[0, 5000]`, default `250`, unit `k_calls`) — monthly API call volume in thousands
  - `storage_gb` (`[0, 10000]`, default `500`, unit `gb`) — cloud storage footprint in GB
  - `seats` (`[1, 500]`, default `25`, unit `seats`) — licensed user seats at `$12/seat`
- **Discrete circumstances (`circumstances`):**
  - `region`: `us` (`1.00x` usage), `eu` (`1.10x` usage), `apac` (`1.15x` usage)
  - `billing_cycle`: `monthly` (`1.00x`), `annual` (`0.85x` — 15% annual prepayment discount)
  - `contract_tier`: `auto`, `starter`, `growth`, `scale`
- **Plan structures:**
  - `starter_cost`: `$49` platform fee + `100%` regional usage + `100%` seats (capped at `4500k` monthly API calls when `contract_tier=starter`)
  - `growth_cost`: `$249` platform fee + `75%` regional usage + `90%` seats, minus a hard `$180` volume-seat credit cliff when `seats >= 50`
  - `scale_cost`: `$699` platform fee + `45%` regional usage + `70%` seats
- **Key outputs:** `auto_best_cost`, `effective_monthly_cost`, `recommended_plan` (`Sym`), and `billing_flags` (`Set`).

## 1. Validate the graph schema (`validate`)

```sh
cargo run -p graphula-cli -- validate fixtures/saas-tiered-pricing.json
```

## 2. Discretize progressive API tiers and plan crossovers (`atlas`)

Sweep `api_calls_k` across `[0, 5000]` at default `storage_gb=500, seats=25, region=us, billing_cycle=monthly, contract_tier=auto`:

```sh
cargo run -p graphula-cli -- atlas fixtures/saas-tiered-pricing.json \
  --axis api_calls_k --min 0 --max 5000 \
  --output effective_monthly_cost --output recommended_plan --output billing_flags
```

Graphula partitions the curve into 8 exact regimes:
- Bracket kinks at `100`, `1000`, and `3000` (`0.50 -> 0.30 -> 0.20 -> 0.10` per `k_calls`, scaled to `0.15` and `0.075` once `growth` takes over).
- Plan crossover `starter -> growth` at `api_calls_k = 2300`.
- Derived flag transitions in `billing_flags` at `3000` (`+high_api_volume`) and `4500` (`+exceeds_starter_cap`).

Inspect the `outside_scope` gate when locked to `contract_tier=starter`:

```sh
cargo run -p graphula-cli -- atlas fixtures/saas-tiered-pricing.json \
  --axis api_calls_k --min 0 --max 5000 \
  --circumstance contract_tier=starter \
  --output effective_monthly_cost --output recommended_plan
```

For `api_calls_k` in `(4500, 5000]`, both `effective_monthly_cost` and `recommended_plan` resolve to `outsideScope(starter plan capped at 4500k monthly API calls)`.

## 3. Detect the hard volume-seat credit cliff (`cliffs`)

Sweep `seats` from `1` to `500` starting near `seats=48`:

```sh
cargo run -p graphula-cli -- cliffs fixtures/saas-tiered-pricing.json \
  --axis seats --min 1 --max 500 --at 48 \
  --output effective_monthly_cost --output recommended_plan --output growth_seat_credit
```

Graphula reports:
- Nearest upper boundary `+2` at `seats = 50` (`[cliff]`): `growth_seat_credit` jumps `+180`, `effective_monthly_cost` drops `-88.75`, and `recommended_plan` flips `starter -> growth`.
- Plan transition `growth -> scale` at `seats = 238.125` (`1905/8`).

## 4. Partition the 2D API × storage plane (`atlas2d`)

Compute exact convex polygons across `api_calls_k ∈ [0, 5000] × storage_gb ∈ [0, 10000]`:

```sh
cargo run -p graphula-cli -- atlas2d fixtures/saas-tiered-pricing.json \
  --axis-x api_calls_k --min-x 0 --max-x 5000 \
  --axis-y storage_gb --min-y 0 --max-y 10000 \
  --output recommended_plan --output effective_monthly_cost
```

Graphula yields 24 exact convex polygons and 33 shared edges summing to exact area `50000000` (`area_fraction == 1`), covering all three optimal plan regimes (`starter`, `growth`, `scale`).

## 5. Jump a non-convex cliff with exact optimization (`optimize`)

Find the lowest-cost seat count that qualifies for the Growth plan (`recommended_plan==growth`) or triggers the volume-seat credit (`billing_flags~volume_seat_credit`):

```sh
cargo run -p graphula-cli -- optimize fixtures/saas-tiered-pricing.json \
  --axis seats --min 1 --max 500 \
  --minimize effective_monthly_cost \
  --where "recommended_plan==growth" \
  --output recommended_plan --output growth_seat_credit
```

Graphula identifies the exact global optimum at `seats = 50` (`effective_monthly_cost = 755.25`, `growth_seat_credit = 180`, `recommended_plan = "growth"`).

## 6. Solve the minimal 2D usage counterfactual (`flip2d`)

Starting from default usage `(api_calls_k=250, storage_gb=500)` on the `starter` plan, find the shortest weighted-L1 change to reach `growth` (and `scale`):

```sh
cargo run -p graphula-cli -- flip2d fixtures/saas-tiered-pricing.json \
  --axis-x api_calls_k --min-x 0 --max-x 5000 --at-x 250 \
  --axis-y storage_gb --min-y 0 --max-y 10000 --at-y 500 \
  --step 1 --target "recommended_plan==growth" \
  --output effective_monthly_cost --output recommended_plan

cargo run -p graphula-cli -- flip2d fixtures/saas-tiered-pricing.json \
  --axis-x api_calls_k --min-x 0 --max-x 5000 --at-x 250 \
  --axis-y storage_gb --min-y 0 --max-y 10000 --at-y 500 \
  --step 1 --target "recommended_plan==scale" \
  --output effective_monthly_cost --output recommended_plan
```

Both counterfactuals return exact, step-verified coordinates: `(2300, 500)` (`L1 = 2050`) for `growth`, and `(5000, 3000)` (`L1 = 7250`) for `scale`.

Add `--json` to any command above for canonical machine-readable output.
