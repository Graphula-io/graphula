#!/bin/sh
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

"$CARGO" build --quiet -p graphula-cli
BIN="$ROOT/target/debug/graphula"

echo "[m0] 1. validate fixtures"
"$BIN" validate fixtures/craneq-parity.json >/dev/null
"$BIN" validate fixtures/us-tax-2024.json >/dev/null

echo "[m0] 2. prove CraneQ § 1015 dual-basis gift (usd_cents) & § 63 (usd) parity"
PARITY_ATLAS="$("$BIN" atlas fixtures/craneq-parity.json \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss --json)"

PARITY_UNRES="$("$BIN" eval fixtures/craneq-parity.json \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=missing --param gift_fmv=8000 --param proceeds=9000 \
  --output realized_gain_loss --json)"

PARITY_SCOPE="$("$BIN" eval fixtures/craneq-parity.json \
  --circumstance basis_mode=special_treatment \
  --param proceeds=9000 \
  --output realized_gain_loss --json)"

PARITY_SEC63="$("$BIN" eval fixtures/craneq-parity.json \
  --circumstance deduction_case=ordinary \
  --circumstance filing_category=joint_return \
  --param additional_deduction=1550 \
  --output basic_standard_deduction_2024 --output standard_deduction_2024 --json)"

echo "[m0] 3. prove 2024 federal tax scenario atlas, cliffs, and counterfactual diff"
TAX_ATLAS="$("$BIN" atlas fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --circumstance qualifying_children=0 \
  --param pretax_401k=0 \
  --output total_tax --output roth_ira_limit --output net_cash --json)"

TAX_CLIFFS="$("$BIN" cliffs fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single \
  --circumstance qualifying_children=0 \
  --param pretax_401k=0 \
  --at 160000 \
  --output total_tax --output roth_ira_limit --json)"

TAX_DIFF="$("$BIN" diff fixtures/us-tax-2024.json \
  --axis salary --min 0 --max 400000 \
  --a-circumstance filing_status=single --a-circumstance qualifying_children=0 \
  --a-param salary=165000 --a-param pretax_401k=0 \
  --b-circumstance filing_status=married_joint --b-circumstance qualifying_children=1 \
  --b-param salary=250000 --b-param pretax_401k=23000 \
  --output total_tax --output roth_ira_limit --output net_cash --json)"

python3 -I -B - "$PARITY_ATLAS" "$PARITY_UNRES" "$PARITY_SCOPE" "$PARITY_SEC63" "$TAX_ATLAS" "$TAX_CLIFFS" "$TAX_DIFF" <<'PY'
import json, sys

parity_atlas = json.loads(sys.argv[1])
parity_unres = json.loads(sys.argv[2])
parity_scope = json.loads(sys.argv[3])
parity_sec63 = json.loads(sys.argv[4])
tax_atlas = json.loads(sys.argv[5])
tax_cliffs = json.loads(sys.argv[6])
tax_diff = json.loads(sys.argv[7])

# 1. Exact 3-regime dual-basis gift parity in usd_cents (matching PropertyBasis.lean)
notations = [r["interval"]["notation"] for r in parity_atlas["regimes"]]
assert notations == ["[0, 8000)", "[8000, 10000]", "(10000, 20000]"], f"unexpected gift regimes: {notations}"
assert parity_atlas["regimes"][0]["outputs"]["realized_gain_loss"]["formula"]["expr"] == "proceeds - 8000"
assert parity_atlas["regimes"][1]["outputs"]["realized_gain_loss"]["formula"]["expr"] == "0"
assert parity_atlas["regimes"][2]["outputs"]["realized_gain_loss"]["formula"]["expr"] == "proceeds - 10000"

# 2. 3-valued epistemic/scope outcomes (aligned to Lean PropertyBasis.lean statutory strings)
assert parity_unres["outputs"]["realized_gain_loss"]["status"] == "unresolved"
assert parity_unres["outputs"]["realized_gain_loss"]["missing"] == "carryover basis"
assert parity_scope["outputs"]["realized_gain_loss"]["status"] == "outsideScope"
assert parity_sec63["outputs"]["basic_standard_deduction_2024"]["value"] == "29200"
assert parity_sec63["outputs"]["standard_deduction_2024"]["value"] == "30750"

# 3. 2024 tax scenario boundaries: hard cliff + Roth phaseout + SS cap + Additional Medicare
boundaries_by_at = {b["at"]: b for b in tax_atlas["boundaries"]}
assert "38250" in boundaries_by_at, f"missing Saver's Credit cliff: {sorted(boundaries_by_at)}"
assert boundaries_by_at["38250"]["kind"] == "cliff"
assert boundaries_by_at["38250"]["value_jumps"]["total_tax"] == "200"

assert "146000" in boundaries_by_at and "161000" in boundaries_by_at
assert "168600" in boundaries_by_at
assert boundaries_by_at["168600"]["kind"] == "kink"
assert boundaries_by_at["168600"]["slope_jumps"]["total_tax"] == "-0.062"

assert "200000" in boundaries_by_at
assert boundaries_by_at["200000"]["slope_jumps"]["total_tax"] == "0.009"

# 4. Cliff proximity at 160000: nearest lower = 146000 (-14000), nearest upper = 161000 (+1000)
prox = tax_cliffs["proximity"]
assert prox["nearest_lower"]["distance"] == "14000", prox
assert prox["nearest_upper"]["distance"] == "1000", prox

# 5. Counterfactual scenario diff checks: Scenario B has AGI 227000 (< 230000 MFJ Roth start) so Roth unlocks from 0 -> 7000
assert tax_diff["a"]["outputs"]["roth_ira_limit"]["value"] == "0"
assert tax_diff["b"]["outputs"]["roth_ira_limit"]["value"] == "7000"
assert tax_diff["output_deltas"]["roth_ira_limit"] == "7000"
assert "roth_po_mfj:full" in tax_diff["activated_branches"]
assert "roth_po_single:exhausted" in tax_diff["deactivated_branches"]

print("[m0] all semantic parity, cliff/kink, proximity, and diff assertions passed")
PY

echo "[m0] 4. discriminating failure checks (invalid float, cycle, non-affine sweep must fail)"
TMPDIR_M0="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M0"' EXIT
trap 'exit 130' INT TERM

cat > "$TMPDIR_M0/float.json" <<'EOF'
{"schema":"graphula/v1","id":"f","title":"F","nodes":[{"id":"a","expr":{"op":"const","value":0.24}}]}
EOF
if "$BIN" validate "$TMPDIR_M0/float.json" >/dev/null 2>&1; then
  echo "FAIL: float literal was unexpectedly accepted" >&2
  exit 1
fi

cat > "$TMPDIR_M0/cycle.json" <<'EOF'
{"schema":"graphula/v1","id":"c","title":"C","nodes":[{"id":"a","expr":{"op":"ref","node":"b"}},{"id":"b","expr":{"op":"ref","node":"a"}}]}
EOF
if "$BIN" validate "$TMPDIR_M0/cycle.json" >/dev/null 2>&1; then
  echo "FAIL: cyclic graph was unexpectedly accepted" >&2
  exit 1
fi

cat > "$TMPDIR_M0/non_affine.json" <<'EOF'
{"schema":"graphula/v1","id":"q","title":"Q","params":[{"name":"x","min":"0","max":"10","default":"1"}],"nodes":[{"id":"sq","expr":{"op":"mul","lhs":{"op":"param","name":"x"},"rhs":{"op":"param","name":"x"}}}]}
EOF
if "$BIN" atlas "$TMPDIR_M0/non_affine.json" --axis x --min 0 --max 10 --output sq >/dev/null 2>&1; then
  echo "FAIL: non-affine sweep was unexpectedly accepted in M0" >&2
  exit 1
fi

echo "[m0] PASS"
