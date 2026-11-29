# Quickstart

## Prerequisites

- Rust toolchain (`rustc` and `cargo`, edition 2021). Graphula has **zero external crate dependencies** and builds offline.

## 1. Build and verify

```sh
cargo build --workspace
sh hack/ci.sh
```

## 2. Inspect the CraneQ-aligned parity fixture

This synthetic fixture models a post-1920 outright gift with \$100 carryover basis and \$80 gift-date FMV (matching `craneq-io/engine`'s `PropertyBasis.lean`) plus the 2024 basic standard deduction (`Section63.lean`):

```sh
cargo run -p graphula-cli -- atlas fixtures/craneq-parity.json \
  --axis proceeds --min 0 --max 200 \
  --circumstance basis_mode=outright_gift \
  --circumstance deduction_case=ordinary \
  --circumstance filing_category=other \
  --param carryover_basis=100 \
  --param gift_fmv=80 \
  --output realized_gain_loss
```

Observed structural regimes:
- `[0, 80)`: `1*x - 80` (realized loss — uses lower FMV loss basis)
- `[80, 100]`: `0` (dual-basis dead zone — neither gain nor loss)
- `(100, 200]`: `1*x - 100` (realized gain — uses higher carryover gain basis)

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

Add `--json` to any command for canonical JSON output.
