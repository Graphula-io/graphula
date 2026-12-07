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

"$CARGO" build --quiet -p graphula-cli -p graphula-ffi
BIN="$ROOT/target/debug/graphula"

TMPDIR_M3="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M3"' EXIT
trap 'exit 130' INT TERM

echo "[m3] 1. validate clean-room 8-signal web categorization fixtures (v1 & v2)"
"$BIN" validate fixtures/web-categorization.json >/dev/null
"$BIN" validate fixtures/web-categorization-v2.json >/dev/null

echo "[m3] 2. prove human decimal UX + verified --step attained counterfactuals"
OPT_HUMAN="$("$BIN" optimize fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --minimize total_tax --where "net_cash>=32600" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param salary=42000 --output savers_credit_cliff)"

FLIP_STEP1="$("$BIN" flip2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 --at-x 75 \
  --axis-y trust_score --min-y 0 --max-y 100 --at-y 20 \
  --step 1 --target "verdict==allow" --output composite_risk --json)"

FLIP_STEP001="$("$BIN" flip fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 --at 75 \
  --param trust_score=20 --step 0.01 \
  --target "verdict==allow" --output composite_risk --json)"

echo "[m3] 3. prove 8-signal multi-axis sensitivity radar (rank-axes + override pruning)"
RANK_WEB="$("$BIN" rank-axes fixtures/web-categorization.json \
  --param lexical_entropy=60 --param domain_age_days=10 --param brand_similarity=60 \
  --param script_obfuscation=35 --param reputation_score=20 \
  --output risk_score --output content_category --output action --json)"

RANK_PRUNED="$("$BIN" rank-axes fixtures/web-categorization.json \
  --circumstance policy_override=blocklist \
  --output action --json)"

echo "[m3] 4. prove deterministic batch corpus evaluation, v1->v2 migration matrix, and continuous policy transition"
BATCH_CMP="$("$BIN" batch fixtures/web-categorization.json \
  --input fixtures/web-categorization-sample.jsonl \
  --compare fixtures/web-categorization-v2.json \
  --output risk_score --output content_category --output action --json)"

TRANS_WEB="$("$BIN" transition fixtures/web-categorization.json fixtures/web-categorization-v2.json \
  --axis brand_similarity --min 0 --max 100 \
  --param lexical_entropy=60 --param domain_age_days=10 \
  --param script_obfuscation=35 --param reputation_score=20 \
  --output risk_score --output content_category --output action --json)"

echo "[m3] 5. prove upgraded 1D SVG curve + cliff arrows and 2D counterfactual flip arrow HTML exports"
"$BIN" export-html fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --minimize total_tax --where "net_cash>=32600" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param salary=42000 --output total_tax --output net_cash \
  --out "$TMPDIR_M3/tax_curve.html"

"$BIN" export-html fixtures/web-categorization.json \
  --axis-x brand_similarity --min-x 0 --max-x 100 \
  --axis-y reputation_score --min-y 0 --max-y 100 \
  --param lexical_entropy=60 --param domain_age_days=10 --param script_obfuscation=35 \
  --flip-at-x 60 --flip-at-y 20 --target "action==allow" --step 1 \
  --output action --output content_category \
  --out "$TMPDIR_M3/web_flip.html"

python3 -I -B - "$OPT_HUMAN" "$FLIP_STEP1" "$FLIP_STEP001" "$RANK_WEB" "$RANK_PRUNED" "$BATCH_CMP" "$TRANS_WEB" "$TMPDIR_M3/tax_curve.html" "$TMPDIR_M3/web_flip.html" <<'PY'
from fractions import Fraction
import json, pathlib, sys

opt_human = sys.argv[1]
flip1 = json.loads(sys.argv[2])
flip001 = json.loads(sys.argv[3])
rank_web = json.loads(sys.argv[4])
rank_pruned = json.loads(sys.argv[5])
batch_cmp = json.loads(sys.argv[6])
trans_web = json.loads(sys.argv[7])
html_curve = pathlib.Path(sys.argv[8]).read_text(encoding="utf-8")
html_flip = pathlib.Path(sys.argv[9]).read_text(encoding="utf-8")

# 1. Human decimal UX shows decimal + exact fraction
assert "3785.23 (exact: 83275/22)" in opt_human, opt_human
assert "5614.77 (exact: 123525/22)" in opt_human, opt_human

# 2. Attained discrete counterfactual steps are verified
assert flip1["best"]["attained"] is False
assert flip1["best"]["actionable"]["target_at"] == {"x": "64", "y": "20"}, flip1["best"]
assert flip1["best"]["actionable"]["outputs"]["verdict"]["sym"] == "allow"
assert flip001["best"]["actionable"]["target_at"] == "64.61", flip001["best"]
assert flip001["best"]["actionable"]["outputs"]["verdict"]["sym"] == "allow"

# 3. 8-signal rank-axes + complete blocklist pruning across all 8 signals
assert len(rank_web["axes"]) == 8
assert rank_web["axes"][0]["nearest_label_flip"] is not None
assert len(rank_pruned["axes"]) == 8
assert all(a["pruned_zero_influence"] and a["regimes_count"] == 1 for a in rank_pruned["axes"])

# 4. Batch corpus audit + transition matrix + continuous flip fraction
assert batch_cmp["total_records"] == 12
assert batch_cmp["drifted_records"] >= 2
assert batch_cmp["transition_matrix"]["action"]["warn -> block"] == 1
assert batch_cmp["transition_matrix"]["action"]["allow -> warn"] == 1
assert batch_cmp["status_counts"]["action"]["unresolved"] == 1
assert batch_cmp["status_counts"]["action"]["outsideScope"] == 1
# v1 -> v2 continuous policy transition:
# - content_category flips on [55, 65): 10/100 = 1/10
# - action flips on BOTH [0, 45/7) (allow -> warn from warn cutoff 40->35) AND [55, 65) (warn -> block): (45/7 + 10)/100 = 23/140!
assert Fraction(trans_web["sym_flip_fractions"]["content_category"]) == Fraction(1, 10), trans_web
assert Fraction(trans_web["sym_flip_fractions"]["action"]) == Fraction(23, 140), trans_web

# 5. Upgraded SVG curve + cliff label + 2D counterfactual arrow + zero external URLs
assert "Exact Piecewise-Linear Curve" in html_curve
assert "CLIFF @" in html_curve
assert "curve-seg" in html_curve
assert "Exact 2D Counterfactual Flip" in html_flip
assert 'marker-end="url(#arrow)"' in html_flip
assert "Verified step (1):" in html_flip
for name, doc in [("tax_curve", html_curve), ("web_flip", html_flip)]:
    assert "http://" not in doc and "https://" not in doc, f"external URL in {name}"

print("[m3] all human-UX, --step, rank-axes, batch, transition, and visual SVG assertions passed")
PY

echo "[m3] 6. prove Python ctypes FFI rank_axes and flip2d(step=1)"
python3 -I -B - "$ROOT" <<'PY'
import json, pathlib, sys
root = pathlib.Path(sys.argv[1])
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ffi = GraphulaFFI()
web = json.loads((root / "fixtures" / "web-categorization.json").read_text(encoding="utf-8"))
r = ffi.rank_axes(web, params={"brand_similarity": "60", "domain_age_days": "10", "lexical_entropy": "60", "script_obfuscation": "35", "reputation_score": "20"}, outputs=["action", "content_category"])
assert r["ok"] is True and len(r["axes"]) == 8 and r["axes"][0]["nearest_label_flip_margin"] is not None, r

cat = json.loads((root / "fixtures" / "derived-categorization.json").read_text(encoding="utf-8"))
fl = ffi.flip2d(cat, axis_x="anomaly_score", axis_y="trust_score", at_x="75", at_y="20", targets=["verdict==allow"], step="1")
assert fl["ok"] is True and fl["best"]["actionable"]["target_x"] == "64", fl
print("[m3] Python ctypes FFI rank_axes + flip2d(step=1) verified")
PY

echo "[m3] 7. discriminating failure check (floating-point batch JSONL rejected fail-closed)"
cat > "$TMPDIR_M3/bad_batch.jsonl" <<'EOF'
{"id":"bad-float","params":{"brand_similarity":60.5}}
EOF
if "$BIN" batch fixtures/web-categorization.json --input "$TMPDIR_M3/bad_batch.jsonl" >/dev/null 2>&1; then
  echo "FAIL: floating-point batch JSONL literal was unexpectedly accepted" >&2
  exit 1
fi

echo "[m3] PASS"
