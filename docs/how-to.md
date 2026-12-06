# How-To Guides & Troubleshooting

All commands below assume the repository root and use strictly synthetic reference packs in [`fixtures/`](../fixtures/).

## Recipe 1: Find Every Tax Cliff & Jump a Non-Convex Optimum

Extract an exact 1D regime partition across salary and find the constrained global maximum of `net_cash` across disconnected tax/credit cliffs:

```sh
cargo run --release -p graphula-cli -- atlas fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 250000 \
  --circumstance filing_status=single -c qualifying_children=0 \
  --param pretax_401k=0 \
  --output total_tax --output net_cash --output savers_credit_cliff

cargo run --release -p graphula-cli -- optimize fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 100000 \
  --circumstance filing_status=single -c qualifying_children=0 \
  --param pretax_401k=0 \
  --maximize net_cash --where "savers_credit_cliff==0"
```

## Recipe 2: Discretize a 2D Space & Solve a Weighted-L1 Counterfactual Flip

Partition two signals into exact rational convex polygons, then find the smallest integer-snapped (`--step 1`) change flipping `"review"`/`"block"` to `"allow"`:

```sh
cargo run --release -p graphula-cli -- atlas2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output composite_risk --output verdict

cargo run --release -p graphula-cli -- flip2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 --at-x 75 \
  --axis-y trust_score --min-y 0 --max-y 100 --at-y 20 \
  --weight-x 2 --weight-y 1 --step 1 \
  --target "verdict==allow"
```

## Recipe 3: Break a Pareto Wall with Continuous 1D & Joint 2D Tuning

Identify override-locked false positives via `calibrate`, sweep a signal weight continuously via `tune`, then inspect joint threshold × weight regions via `tune2d`:

```sh
# 1. Inspect active-branch FP/FN blame
cargo run --release -p graphula-cli -- calibrate fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --output verdict --positive impersonation

# 2. Exact continuous 1D weight sweep
cargo run --release -p graphula-cli -- tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param visual_weight --output verdict --positive impersonation --objective f1

# 3. Exact joint 2D threshold x weight arrangement + connected region boundaries
cargo run --release -p graphula-cli -- tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold --param-y visual_weight \
  --output verdict --positive impersonation --json
```

## Recipe 4: Embed Graphula in Stdlib Go (`CGO_ENABLED=0`)

Build the Rust CLI once, then construct exact float-free graphs and invoke hardened `Client` calls in Go:

```sh
cargo build --release -p graphula-cli
```

```go
package main

import (
	"context"
	"fmt"
	"log"
	"time"

	graphula "github.com/graphula-io/graphula/bindings/go"
)

func main() {
	g := graphula.NewGraph("policy-v1", "Synthetic Risk Rule")
	sig := g.Param("signal", graphula.WithRange(graphula.Int(0), graphula.Int(100)), graphula.WithDefault(graphula.Int(0)))
	cut := g.Param("cutoff", graphula.WithRange(graphula.Int(20), graphula.Int(80)), graphula.WithDefault(graphula.Int(50)))
	g.Node("verdict", graphula.When(sig.Ge(cut), graphula.Sym("flag"), graphula.Sym("ok"), "threshold-rule"))

	// Prefer explicit binary or GRAPHULA_BIN in production; WithWorkspaceDiscovery() is opt-in.
	client, err := graphula.NewClient(
		graphula.WithBinary("./target/release/graphula"),
		graphula.WithCleanEnv(nil),
		graphula.WithTimeout(30*time.Second),
		graphula.WithMaxOutputBytes(16<<20),
	)
	if err != nil {
		log.Fatal(err)
	}

	atlas, err := client.Atlas(context.Background(), g, graphula.AtlasOptions{
		Axis: "signal", Min: graphula.Int(0), Max: graphula.Int(100), Outputs: []string{"verdict"},
	})
	if err != nil {
		log.Fatal(err)
	}
	fmt.Printf("Regimes: %d\n", len(atlas.Regimes))
}
```

## Recipe 5: Export Zero-CDN Interactive HTML Explorers

Generate standalone offline HTML files (`export-html --out`, `tune --html`, `tune2d --html`):

```sh
# Standalone 2D regime explorer with constrained optimum
cargo run --release -p graphula-cli -- export-html fixtures/us-tax-2024.json \
  --axis-x salary --min-x 0 --max-x 250000 \
  --axis-y pretax_401k --min-y 0 --max-y 23000 \
  -c filing_status=single -c qualifying_children=0 \
  --output total_tax --output net_cash --maximize net_cash \
  --out tax-cliff-2d.html

# Standalone joint 2D tuning plateau heatmap
cargo run --release -p graphula-cli -- tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold --param-y visual_weight \
  --output verdict --positive impersonation \
  --html tune2d-plateau.html
```

## Recipe 6: Differential Oracle Verification & Reproducing Property Seeds

Verify Graphula against an external `graphula.witness/v1` oracle stub, adaptively bisect a black-box oracle, or reproduce a specific randomized differential test seed:

```sh
# Verify exact 1D tax witnesses against reference stub
cargo run --release -p graphula-cli -- verify fixtures/craneq-parity.json \
  --oracle "python3 hack/acceptance/craneq_oracle_stub.py" \
  --rule irc_1015_gift_gain_loss --axis amount_realized --min 0 --max 200 \
  --circumstance asset_kind=gift --param donor_basis=100 --param fmv_at_gift=80 \
  --output gift_gain_loss --unit usd_cents --context mode=basis_gain_loss

# Reproduce a single randomized differential seed for 1D sweep checks
GRAPHULA_CHECK_SEED=42 GRAPHULA_CHECK_CASES=1 cargo test -p graphula-core --test differential_1d
```

## Recipe 7: Local Pre-Commit Gate & CI Hygiene

Always run the single commit gate locally before pushing (hosted GitHub Actions in [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) runs the exact same script, conserving hosted CI minutes):

```sh
sh hack/ci.sh
```

Every commit on `main` must use DCO sign-off and Conventional Commits (`git commit -s -m "type(scope): summary"`).

---

## Troubleshooting Matrix

| Symptom / Error | Root Cause | Resolution |
|---|---|---|
| `NonAffineSweep` | Multiplying two nodes/expressions that both vary along the swept axis (or an unrequested node doing so) | Sweep one axis at a time with the other fixed via `--param`, or inspect node dependencies |
| `CellLimitExceeded` | 2D separating line intersections exceed `--max-cells` (default `2048` for `atlas2d`, `1048576` for `tune2d`) | Narrow `[min_x, max_x]` / `[min_y, max_y]`, lock circumstance overrides, or raise `--max-cells` within the ceiling (`1000000` / `16777216`) |
| `RationalError::Overflow` | Chained non-parallel line intersections exceed `i128` numerator/denominator capacity | Scale rational inputs to smaller common denominators or narrow box bounds |
| `tag v0.1.0 is not present` in `m6.sh` | Shallow clone or missing git tags; `m6.sh` runs regression checks against `git archive v0.1.0` | Fetch tags: `git fetch --tags origin` or `git fetch --tags upstream` |
| `graphula: could not locate "graphula"` in Go SDK | Hardened `NewClient()` does not scan `target/` unless opted in | Build `graphula-cli`, then pass `WithBinary(...)`, set `GRAPHULA_BIN`, add to `PATH`, or pass `WithWorkspaceDiscovery()` for local dev |
| `wasm32-unknown-unknown` build failure in `cargo build --target wasm32-unknown-unknown -p graphula-ffi` | Rust WASM target not installed in active toolchain | Install once offline-compatible target component: `rustup target add wasm32-unknown-unknown` |
| Exit code `2` on `optimize*`, `flip*`, or `tune*` | Graph is valid, but zero feasible regions satisfy `--where`, `--target`, or `--max-fpr`/`--min-precision`/`--min-recall` | Relax constraint bounds, inspect regime values with `atlas`/`atlas2d`, or remove `--step` snapping to check continuous feasibility |
