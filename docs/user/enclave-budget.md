# Non-Speculative Hardware Enclave & Matrix-Accelerator Budget

When designing non-speculative hardware enclaves or matrix-accelerator kernels, execution ratification depends on piecewise-affine cycle budgets, chunked FIFO refill cliffs, on-chip SRAM limits, and hardware capability flags:

1. **Exact budget boundaries:** How large can the inner accumulation trip count `inner_dim_k` grow under a fixed `cycle_budget` without crossing a FIFO burst step or exceeding cycle headroom?
2. **Counterfactual recovery:** When a kernel fails ratification (`budget_exceeded`), what is the minimal exact and integer-step change in `(inner_dim_k, cycle_budget)` to recover `ratified` status?
3. **Capability-gated pruning:** When `capability_level=none`, does the policy engine mathematically sever all numeric parameters from the verdict?

The clean-room synthetic domain pack lives in [fixtures/enclave-accelerator-budget.json](../../fixtures/enclave-accelerator-budget.json) (`4` bounded parameters, `3` categorical circumstances, `6` nodes).

## 1. Validate the formula graph

```sh
cargo run -p graphula-cli -- validate fixtures/enclave-accelerator-budget.json
```

## 2. Exact 2D regime atlases (`atlas2d`)

Sweep `inner_dim_k in [1, 64]` against `cycle_budget in [100, 4000]` under the default stratum (`tile_shape=8x8`, `capability_level=io_bounded`, `target_fabric=compact_fpga`):

```sh
cargo run -p graphula-cli -- atlas2d fixtures/enclave-accelerator-budget.json \
  --axis-x inner_dim_k --axis-y cycle_budget \
  --output ratification_verdict --output enclave_tags --output cycle_headroom
```

Graphula partitions the `245700`-unit domain into **8 exact convex polygons** and **13 adjacencies**, capturing the 16-iteration FIFO burst cliffs (`inner_dim_k = 16, 32, 48`) and exact linear `ratified` / `budget_exceeded` borders.

Sweep `sram_pages in [1, 16]` against `output_bytes in [0, 1024]` to inspect the fabric SRAM cliff (`sram_pages > 8` on `compact_fpga`) and I/O buffer boundary (`output_bytes > 512`):

```sh
cargo run -p graphula-cli -- atlas2d fixtures/enclave-accelerator-budget.json \
  --axis-x sram_pages --axis-y output_bytes \
  --output ratification_verdict --output enclave_tags
```

## 3. Capability `none` cone-of-influence pruning (`atlas2d` & `explain`)

Under `--circumstance capability_level=none`, `first_match` short-circuits before reading `tile_cycle_cost`, `cycle_headroom`, `sram_pages`, or `output_bytes` — collapsing the entire 2D sweep into **1 flat `outsideScope` regime** (`100.00%` of area, `0` adjacencies):

```sh
cargo run -p graphula-cli -- atlas2d fixtures/enclave-accelerator-budget.json \
  --axis-x inner_dim_k --axis-y cycle_budget \
  --circumstance capability_level=none \
  --output ratification_verdict --output enclave_tags
```

Running `explain` under the same circumstance reports `LOCKED BY POLICY OVERRIDE` and confirms all 4 bounded numeric axes are pruned to zero influence:

```sh
cargo run -p graphula-cli -- explain fixtures/enclave-accelerator-budget.json \
  --circumstance capability_level=none \
  --param inner_dim_k=48 --param cycle_budget=600 \
  --output ratification_verdict
```

## 4. Exact 2D optimization (`optimize2d`)

Maximize `inner_dim_k` subject to `ratification_verdict==ratified` under `tile_shape=8x8` (default):

```sh
cargo run -p graphula-cli -- optimize2d fixtures/enclave-accelerator-budget.json \
  --axis-x inner_dim_k --axis-y cycle_budget \
  --maximize inner_dim_k \
  --where "ratification_verdict==ratified"
```

Graphula attains `inner_dim_k = 64` at `cycle_budget = 3280` (`Regime #7`). Under the heavier `tile_shape=16x16`, `4000` cycles is reached before `k = 64`, and Graphula finds the exact rational optimum **`2018/37` (`~54.54`)** at `cycle_budget = 4000`:

```sh
cargo run -p graphula-cli -- optimize2d fixtures/enclave-accelerator-budget.json \
  --axis-x inner_dim_k --axis-y cycle_budget \
  --circumstance tile_shape=16x16 \
  --maximize inner_dim_k \
  --where "ratification_verdict==ratified"
```

## 5. Point explanation & integer-step counterfactual recovery (`explain` & `flip2d --step 1`)

Inspect why `(inner_dim_k=48, cycle_budget=600)` is rejected (`tile_cycle_cost = 2356`, `cycle_headroom = -1756`, `ratification_verdict = "budget_exceeded"`, `enclave_tags = {over_budget}`):

```sh
cargo run -p graphula-cli -- explain fixtures/enclave-accelerator-budget.json \
  --param inner_dim_k=48 --param cycle_budget=600 \
  --output tile_cycle_cost --output cycle_headroom \
  --output ratification_verdict --output enclave_tags
```

Compute the shortest weighted-L1 recovery from `(48, 600)` to `ratification_verdict==ratified` with integer step `--step 1`:

```sh
cargo run -p graphula-cli -- flip2d fixtures/enclave-accelerator-budget.json \
  --axis-x inner_dim_k --at-x 48 \
  --axis-y cycle_budget --at-y 600 \
  --step 1 \
  --target "ratification_verdict==ratified" \
  --output tile_cycle_cost --output cycle_headroom
```

Graphula returns both the exact continuous boundary `(inner_dim_k = 95/9, cycle_budget = 600)` (`cycle_headroom = 0`, `L1 = 337/9`) and the verified integer-step point **`(inner_dim_k = 10, cycle_budget = 600)`** (`tile_cycle_cost = 580`, `cycle_headroom = 20`, `L1 = 38`).
