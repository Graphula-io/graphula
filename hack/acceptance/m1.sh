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
# Relative to $ROOT (the cwd): the CLI runs --oracle through sh -c, so an
# interpolated absolute path would be word-split if it contained spaces.
ORACLE="python3 -I hack/acceptance/craneq_oracle_stub.py"

echo "[m1] 1. validate clean-room derived-categorization fixture and upgraded tax fixture"
"$BIN" validate fixtures/derived-categorization.json >/dev/null
"$BIN" validate fixtures/us-tax-2024.json >/dev/null

echo "[m1] 2. prove typed Sym/Set discretization, flip margins, cone-of-influence pruning, and diff on categorization"
CAT_ATLAS="$("$BIN" atlas fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 \
  --circumstance has_credential_prompt=true \
  --param trust_score=20 --param entity_age_days=5 \
  --output composite_risk --output derived_tags --output verdict --json)"

CAT_PRUNED="$("$BIN" atlas fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 \
  --circumstance override_policy=blocklist \
  --param entity_age_days=missing \
  --output verdict --json)"

CAT_DIFF="$("$BIN" diff fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 \
  --a-circumstance has_credential_prompt=false --a-param anomaly_score=65 --a-param trust_score=20 --a-param entity_age_days=30 \
  --b-circumstance has_credential_prompt=true --b-param anomaly_score=65 --b-param trust_score=20 --b-param entity_age_days=5 \
  --output composite_risk --output derived_tags --output verdict --json)"

echo "[m1] 3. prove exact 2D convex-polygon discretization across both domains (tax + categorization)"
TAX_2D="$("$BIN" atlas2d fixtures/us-tax-2024.json \
  --axis-x salary --min-x 120000 --max-x 220000 \
  --axis-y pretax_401k --min-y 0 --max-y 23000 \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --output total_tax --output roth_eligibility_tier --output required_forms --json)"

CAT_2D="$("$BIN" atlas2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output verdict --output derived_tags --json)"

echo "[m1] 4. prove differential oracle verification and black-box adaptive probing (explicit usd_cents vs usd unit parity, context gating, and integer-grid Nat probing)"
VERIFY_GIFT="$("$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss --json)"

VERIFY_MISSING_BASIS="$("$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=missing --param gift_fmv=8000 \
  --output realized_gain_loss --json)"

VERIFY_SEC63="$("$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --strict-nat" \
  --rule us.irc.section63.standard2024 \
  --unit usd --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis additional_deduction --min 0 --max 5000 \
  --circumstance deduction_case=ordinary --circumstance filing_category=joint_return \
  --output standard_deduction_2024 --json)"

PROBE_GIFT="$("$BIN" probe \
  --oracle "$ORACLE --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --max-depth 12 --min-span 10 --json)"

python3 -I -B - "$CAT_ATLAS" "$CAT_PRUNED" "$CAT_DIFF" "$TAX_2D" "$CAT_2D" "$VERIFY_GIFT" "$VERIFY_MISSING_BASIS" "$VERIFY_SEC63" "$PROBE_GIFT" <<'PY'
from fractions import Fraction
import json, sys

cat_atlas = json.loads(sys.argv[1])
cat_pruned = json.loads(sys.argv[2])
cat_diff = json.loads(sys.argv[3])
tax_2d = json.loads(sys.argv[4])
cat_2d = json.loads(sys.argv[5])
verify_gift = json.loads(sys.argv[6])
verify_missing = json.loads(sys.argv[7])
verify_sec63 = json.loads(sys.argv[8])
probe_gift = json.loads(sys.argv[9])

# 1. Categorization 1D label_flip + tag_flip + cone-of-influence pruning
kinds = [b["kind"] for b in cat_atlas["boundaries"]]
assert "label_flip" in kinds, f"expected label_flip boundary in categorization atlas: {kinds}"
assert len(cat_pruned["regimes"]) == 1, f"blocklist override must prune to 1 regime: {cat_pruned}"
assert cat_pruned["regimes"][0]["outputs"]["verdict"]["formula"]["sym"] == "block"

# Scenario diff: adding credential prompt + newly observed flips review -> block and adds escalation tags
assert cat_diff["a"]["outputs"]["verdict"]["sym"] == "review", cat_diff
assert cat_diff["b"]["outputs"]["verdict"]["sym"] == "block", cat_diff
assert cat_diff["label_changes"]["verdict"] == {"from": "review", "to": "block"}
assert "escalation_required" in cat_diff["tag_changes"]["derived_tags"]["added"]

# 2. Exact 2D area conservation on BOTH tax and categorization packs
tax_area = sum(Fraction(r["area"]) for r in tax_2d["regimes"])
assert tax_area == Fraction(tax_2d["total_area"]) == Fraction(100000 * 23000), f"tax 2D area mismatch: {tax_area}"
assert len(tax_2d["regimes"]) == 9, f"expected 9 exact 2D tax regimes, got {len(tax_2d['regimes'])}"
assert len(tax_2d["adjacencies"]) == 10, f"expected 10 tax 2D adjacencies, got {len(tax_2d['adjacencies'])}"
# Verify Form8959 appears above salary=200000
form_sets = [set(r["outputs"]["required_forms"]["formula"]["tags"]) for r in tax_2d["regimes"]]
assert any("Form8959" in s for s in form_sets) and any("Form8959" not in s for s in form_sets)

cat_area = sum(Fraction(r["area"]) for r in cat_2d["regimes"])
assert cat_area == Fraction(cat_2d["total_area"]) == Fraction(10000), f"cat 2D area mismatch: {cat_area}"
assert len(cat_2d["adjacencies"]) >= 4

# 3. Differential oracle verification (determined + unresolved statutory string parity)
assert verify_gift["ok"] is True and verify_gift["total_witnesses"] == 7, verify_gift
assert verify_missing["ok"] is True and verify_missing["total_witnesses"] >= 3, verify_missing
assert verify_sec63["ok"] is True and verify_sec63["total_witnesses"] >= 3, verify_sec63

# 4. Adaptive black-box probe with --grid 1 against strict Nat oracle rediscovers exact [0, 8000], [8000, 10000], [10000, 20000]
assert probe_gift["discovered_boundaries"] == ["8000", "10000"], probe_gift
assert [r["expr"] for r in probe_gift["regimes"]] == ["proceeds - 8000", "0", "proceeds - 10000"], probe_gift

print("[m1] all typed-categorization, 2D polytope, differential verify, and integer-grid adaptive probe assertions passed")
PY

echo "[m1] 5. discriminating failure checks (injected 1-cent bug, unit mismatch, missing context, and static type mismatch must fail)"
if "$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --inject-bug --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss >/dev/null 2>&1; then
  echo "FAIL: injected 1-cent oracle bug was unexpectedly accepted" >&2
  exit 1
fi

if "$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --inject-unit-bug --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --context jurisdiction=usFederal --context period=calendarYear:2024 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss >/dev/null 2>&1; then
  echo "FAIL: mismatched unit (usd vs usd_cents) was unexpectedly accepted" >&2
  exit 1
fi

if "$BIN" verify fixtures/craneq-parity.json \
  --oracle "$ORACLE --strict-nat" \
  --rule us.irc.property_basis.realized2024 \
  --unit usd_cents --grid 1 \
  --axis proceeds --min 0 --max 20000 \
  --circumstance basis_mode=outright_gift \
  --param carryover_basis=10000 --param gift_fmv=8000 \
  --output realized_gain_loss >/dev/null 2>&1; then
  echo "FAIL: missing jurisdiction/period context was unexpectedly accepted" >&2
  exit 1
fi

TMPDIR_M1="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M1"' EXIT
trap 'exit 130' INT TERM
cat > "$TMPDIR_M1/bad_type.json" <<'EOF'
{"schema":"graphula/v1","id":"bt","title":"BT","nodes":[{"id":"v","expr":{"op":"sym","value":"allow"}},{"id":"x","expr":{"op":"add","lhs":{"op":"ref","node":"v"},"rhs":{"op":"const","value":"1"}}}]}
EOF
if "$BIN" validate "$TMPDIR_M1/bad_type.json" >/dev/null 2>&1; then
  echo "FAIL: static type mismatch (sym + num) was unexpectedly accepted" >&2
  exit 1
fi

echo "[m1] PASS"
