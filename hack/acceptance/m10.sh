#!/bin/sh
# M10.1 cited-pack checks and M10.3 fixed-grid vs. exact-atlas proofs.
# M10.2 remains blocked on an external graphula.witness/v1 runner.
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
echo "[m10] M10.1 cited reference pack"
"$CARGO" build -p graphula-cli --quiet
BIN="$TARGET_DIR/debug/graphula"
PACK="$ROOT/fixtures/cited-reference-pack.json"
MISS="$ROOT/hack/acceptance/m10_grid_miss.py"
python3 -I -B "$ROOT/hack/acceptance/m10_1_check.py" "$ROOT" "$BIN"

echo "[m10] M10.3 fixed-grid vs exact-atlas proofs"
# 1. Saver's credit skipped-regime miss: $10,000 grid over [0, 40000] skips (23000, 25000]
python3 -I -B "$MISS" "$PACK" --graphula "$BIN" \
  --mode skipped-regime --axis magi --min 0 --max 40000 --delta 10000 \
  --circumstance filing_status=unmarried \
  --param qualified_savings_contributions=2000 \
  --output savers_credit --output savers_credit_tier >/dev/null

# 2. Roth IRA skipped-regime miss: $1,000 grid over [160000, 161000] skips interior regimes
python3 -I -B "$MISS" "$PACK" --graphula "$BIN" \
  --mode skipped-regime --axis magi --min 160000 --max 161000 --delta 1000 \
  --circumstance filing_status=unmarried --circumstance age_50=no --circumstance lived_apart_all_year=no \
  --output roth_ira_contribution_limit >/dev/null

# 3. Roth IRA sub-grid rational cliff miss: $1 grid over [160570, 160573] cannot locate 1124000/7
python3 -I -B "$MISS" "$PACK" --graphula "$BIN" \
  --mode subgrid-boundary --axis magi --min 160570 --max 160573 --delta 1 \
  --circumstance filing_status=unmarried --circumstance age_50=no --circumstance lived_apart_all_year=no \
  --output roth_ira_contribution_limit >/dev/null

# 4. Negative control: $1,000 grid over Saver's [20000, 30000] hits (23000, 25000] at 24000
if python3 -I -B "$MISS" "$PACK" --graphula "$BIN" \
  --mode skipped-regime --axis magi --min 20000 --max 30000 --delta 1000 \
  --circumstance filing_status=unmarried \
  --param qualified_savings_contributions=2000 \
  --output savers_credit --output savers_credit_tier >/dev/null 2>&1; then
  echo "FAIL: negative control unexpectedly exited 0" >&2
  exit 1
fi
echo "grid-miss: negative control passed (1000-step grid hits Saver's 20% band)"

echo "[m10] PASS"
exit 0
