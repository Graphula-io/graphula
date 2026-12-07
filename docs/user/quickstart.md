# Quickstart

## Prerequisites

- Rust toolchain (`rustc`, `cargo`, `rustfmt`, `clippy`, edition 2021). Graphula has **zero external crate dependencies** and builds offline.
- Go `1.21+` and Python 3 (required by `sh hack/ci.sh` to verify `bindings/go` and the acceptance gates).

## 1. Build and verify

```sh
cargo build --workspace
sh hack/ci.sh
```

## 2. Inspect the CraneQ-aligned parity fixture

This synthetic fixture models a post-1920 outright gift in `usd_cents` (`10000` cents = \$100 carryover basis, `8000` cents = \$80 gift-date FMV, matching `craneq-io/engine`'s `PropertyBasis.lean`) plus the 2024 basic standard deduction in whole-dollar `usd` (`Section63.lean`), with zero implicit unit conversion:

```sh
cargo run -p graphula-cli -- atlas fixtures/craneq-parity.json \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --circumstance deduction_case=ordinary \
  --circumstance filing_category=other \
  --param carryover_basis=10000 \
  --param gift_fmv=8000 \
  --output realized_gain_loss
```

Observed structural regimes (`usd_cents`):
- `[0, 8000)`: `proceeds - 8000` (realized loss — uses lower FMV loss basis)
- `[8000, 10000]`: `0` (dual-basis dead zone — neither gain nor loss)
- `(10000, 20000]`: `proceeds - 10000` (realized gain — uses higher carryover gain basis)

## 3. Discretize a full salary curve into exact tax regimes

```sh
cargo run -p graphula-cli -- atlas fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --param pretax_401k=0 \
  --output total_tax --output roth_ira_limit --output net_cash
```

## 4. Inspect nearest kinks and cliffs from your current salary

```sh
cargo run -p graphula-cli -- cliffs fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --param pretax_401k=0 \
  --at 160000 \
  --output total_tax --output roth_ira_limit
```

## 5. Diff two life/compensation scenarios

Compare `single @ \$165,000` (no 401(k)) against `married_joint @ \$250,000` (maxing a \$23,000 pre-tax 401(k)):

```sh
cargo run -p graphula-cli -- diff fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --a-circumstance filing_status=single --a-param salary=165000 --a-param pretax_401k=0 \
  --b-circumstance filing_status=married_joint --b-param salary=250000 --b-param pretax_401k=23000 \
  --output total_tax --output roth_ira_limit --output net_cash
```

## 6. Run 2D exact convex-polygon discretization (taxes & categorization)

Taxes (`salary × pretax_401k`):

```sh
cargo run -p graphula-cli -- atlas2d fixtures/us-tax-2024.json \
  --axis-x salary --min-x 120000 --max-x 220000 \
  --axis-y pretax_401k --min-y 0 --max-y 23000 \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --output total_tax --output roth_eligibility_tier --output required_forms
```

Clean-room derived-rule categorization (`anomaly_score × trust_score`):

```sh
cargo run -p graphula-cli -- atlas2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output verdict --output derived_tags
```

## 7. Verify against (or adaptively probe) an external oracle

```sh
cargo run -p graphula-cli -- verify fixtures/craneq-parity.json \
  --oracle "python3 hack/acceptance/craneq_oracle_stub.py --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss

cargo run -p graphula-cli -- probe \
  --oracle "python3 hack/acceptance/craneq_oracle_stub.py --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift --param carryover_basis=10000 --param gift_fmv=8000 \
  --max-depth 12 --min-span 10
```

## 8. Optimize levers across non-convex cliffs & solve counterfactual flips

Jump a disconnected tax cliff (`net_cash >= 32600` across the \$200 Saver's Credit cliff):

```sh
cargo run -p graphula-cli -- optimize fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 8000 \
  --minimize total_tax --where "net_cash>=32600" \
  --circumstance filing_status=single --param salary=42000 \
  --output savers_credit_cliff
```

Find the exact minimum weighted-L1 feature perturbation to flip a categorization verdict:

```sh
cargo run -p graphula-cli -- flip2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 --at-x 75 \
  --axis-y trust_score --min-y 0 --max-y 100 --at-y 20 \
  --target "verdict==allow" --output composite_risk
```

Compare two tax years and export a zero-CDN interactive HTML+SVG explorer:

```sh
cargo run -p graphula-cli -- transition fixtures/us-tax-2024.json fixtures/us-tax-2025.json \
  --axis salary --min 0 --max 400000 --output total_tax --output roth_eligibility_tier

cargo run -p graphula-cli -- export-html fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output verdict --out categorization-2d.html
```

Add `--json` to any analysis command for canonical JSON output.
