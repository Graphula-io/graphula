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

TMPDIR_M2="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M2"' EXIT
trap 'exit 130' INT TERM

echo "[m2] 1. prove 1D non-convex tax cliff lever optimization (jumps disconnected Saver's Credit cliff)"
OPT_CLIFF="$("$BIN" optimize fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --minimize total_tax \
  --where "net_cash>=32600" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param salary=42000 \
  --output savers_credit_cliff --json)"

OPT_ROTH="$("$BIN" optimize fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --maximize net_cash \
  --where "roth_eligibility_tier==full" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param salary=155000 \
  --output roth_ira_limit --json)"

echo "[m2] 2. prove 2D constrained polyhedral optimization (salary x pretax_401k)"
OPT_2D="$("$BIN" optimize2d fixtures/us-tax-2024.json \
  --axis-x salary --min-x 120000 --max-x 220000 \
  --axis-y pretax_401k --min-y 0 --max-y 23000 \
  --maximize net_cash \
  --where "roth_eligibility_tier==full" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --output roth_ira_limit --json)"

echo "[m2] 3. prove exact 1D and 2D weighted-L1 counterfactual flip solvers on derived categorization"
FLIP_1D="$("$BIN" flip fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 --at 75 \
  --param trust_score=20 \
  --target "verdict==allow" \
  --output composite_risk --json)"

FLIP_2D_UNIT="$("$BIN" flip2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 --at-x 75 \
  --axis-y trust_score --min-y 0 --max-y 100 --at-y 20 \
  --weight-x 1 --weight-y 1 \
  --target "verdict==allow" \
  --output composite_risk --json)"

FLIP_2D_WEIGHTED="$("$BIN" flip2d fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 --at-x 75 \
  --axis-y trust_score --min-y 0 --max-y 100 --at-y 20 \
  --weight-x 3 --weight-y 1 \
  --target "verdict==allow" \
  --output composite_risk --json)"

echo "[m2] 4. prove multi-period tax transition diff (2024 -> 2025 synthetic schedules)"
"$BIN" validate fixtures/us-tax-2025.json >/dev/null
TRANS_TAX="$("$BIN" transition fixtures/us-tax-2024.json fixtures/us-tax-2025.json \
  --axis salary --min 0 --max 400000 \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param pretax_401k=0 \
  --output total_tax --output roth_eligibility_tier --json)"

echo "[m2] 5. prove zero-CDN interactive static HTML+SVG explorers (1D optimum overlay + 2D polytopes)"
"$BIN" export-html fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --minimize total_tax --where "net_cash>=32600" \
  --circumstance filing_status=single --circumstance qualifying_children=0 \
  --param salary=42000 \
  --output total_tax --output net_cash \
  --out "$TMPDIR_M2/tax_1d.html"

"$BIN" export-html fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output verdict --output derived_tags \
  --out "$TMPDIR_M2/cat_2d.html"

python3 -I -B - "$OPT_CLIFF" "$OPT_ROTH" "$OPT_2D" "$FLIP_1D" "$FLIP_2D_UNIT" "$FLIP_2D_WEIGHTED" "$TRANS_TAX" "$TMPDIR_M2/tax_1d.html" "$TMPDIR_M2/cat_2d.html" <<'PY'
from fractions import Fraction
import json, pathlib, sys

opt_cliff = json.loads(sys.argv[1])
opt_roth = json.loads(sys.argv[2])
opt_2d = json.loads(sys.argv[3])
flip_1d = json.loads(sys.argv[4])
flip_2d_u = json.loads(sys.argv[5])
flip_2d_w = json.loads(sys.argv[6])
trans_tax = json.loads(sys.argv[7])
html_1d = pathlib.Path(sys.argv[8]).read_text(encoding="utf-8")
html_2d = pathlib.Path(sys.argv[9]).read_text(encoding="utf-8")

# 1D non-convex tax cliff jump: exact pretax_401k = 83275/22 gives net_cash=32600 and $200 credit
assert opt_cliff["best"]["attained"] is True, opt_cliff
assert Fraction(opt_cliff["best"]["optimal_at"]) == Fraction(83275, 22), opt_cliff["best"]
assert opt_cliff["best"]["outputs"]["savers_credit_cliff"]["value"] == "200"
assert opt_cliff["best"]["outputs"]["net_cash"]["value"] == "32600"

# 1D symbolic constraint: full Roth at salary=155000 requires minimum pretax_401k = 9000
assert opt_roth["best"]["attained"] is True
assert opt_roth["best"]["optimal_at"] == "9000", opt_roth["best"]
assert opt_roth["best"]["outputs"]["roth_ira_limit"]["value"] == "7000"

# 2D constrained optimum: max net_cash with full Roth on [120k,220k] x [0,23k]
# Along AGI=146000, raising salary+401k together incurs extra FICA payroll tax on gross salary,
# so exact global max net_cash is attained at (salary=146000, pretax_401k=0) => net_cash=110252.5!
assert opt_2d["best"]["attained"] is True
assert opt_2d["best"]["optimal_at"] == {"x": "146000", "y": "0"}, opt_2d["best"]
assert opt_2d["best"]["objective_value"] == "110252.5", opt_2d["best"]
assert opt_2d["best"]["outputs"]["roth_ira_limit"]["value"] == "7000"

# 1D & 2D exact counterfactual flips
assert Fraction(flip_1d["best"]["delta"]) == Fraction(-135, 13), flip_1d["best"]
assert Fraction(flip_2d_u["best"]["delta_x"]) == Fraction(-135, 13), flip_2d_u["best"]
assert Fraction(flip_2d_u["best"]["delta_y"]) == Fraction(0), flip_2d_u["best"]
assert Fraction(flip_2d_w["best"]["delta_x"]) == Fraction(0), flip_2d_w["best"]
assert Fraction(flip_2d_w["best"]["delta_y"]) == Fraction(135, 7), flip_2d_w["best"]

# Multi-period 2024 -> 2025 transition: Roth phaseout shifts 146k..161k -> 150k..165k (8k/400k = 1/50 flips!)
assert Fraction(trans_tax["sym_flip_fractions"]["roth_eligibility_tier"]) == Fraction(1, 50), trans_tax
assert Fraction(trans_tax["max_numeric_divergences"]["total_tax"]["abs_delta"]) > 0

# Self-contained HTML explorers (zero external URLs, valid SVG + optimal marker + polygons)
for name, doc in [("tax_1d", html_1d), ("cat_2d", html_2d)]:
    assert "<svg" in doc and "<!DOCTYPE html>" in doc, name
    assert "http://" not in doc and "https://" not in doc, f"external URL found in {name}"
assert "Exact Optimum" in html_1d and "<circle" in html_1d
assert "<polygon" in html_2d

print("[m2] all optimizer, counterfactual flip, transition, and static HTML assertions passed")
PY

echo "[m2] 6. prove live Python ctypes FFI and compiled C ABI executable against libgraphula_ffi"
python3 -I -B - "$ROOT" <<'PY'
from fractions import Fraction
import json, pathlib, sys

root = pathlib.Path(sys.argv[1])
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ffi = GraphulaFFI()
assert ffi.version, "empty version"

tax = json.loads((root / "fixtures" / "us-tax-2024.json").read_text(encoding="utf-8"))
v = ffi.validate(tax)
assert v["ok"] is True and v["id"] == "us-tax-2024-synthetic", v

opt = ffi.optimize(
    tax,
    axis="pretax_401k",
    min_val="0",
    max_val="23000",
    objective="total_tax",
    direction="minimize",
    constraints=["net_cash>=32600"],
    circumstances={"filing_status": "single", "qualifying_children": "0"},
    params={"salary": "42000"},
    outputs=["savers_credit_cliff"],
)
assert opt["ok"] is True and Fraction(opt["best"]["optimal_at"]) == Fraction(83275, 22), opt

cat = json.loads((root / "fixtures" / "derived-categorization.json").read_text(encoding="utf-8"))
fl = ffi.flip2d(
    cat,
    axis_x="anomaly_score",
    axis_y="trust_score",
    at_x="75",
    at_y="20",
    targets=["verdict==allow"],
)
assert fl["ok"] is True and Fraction(fl["best"]["delta_x"]) == Fraction(-135, 13), fl

# Negative FFI check: floating-point literal must be rejected cleanly with ok=False
bad = ffi._call("graphula_eval_json", json.dumps({"graph": tax, "params": {"salary": 42000.5}}))
assert bad["ok"] is False and "floating-point" in bad["error"], bad

# Strict int validation for max_cells (reject bool/float) and explicit flip2d bounds/max_cells
for bad_mc in (True, 10.5):
    try:
        ffi.atlas2d(cat, "anomaly_score", "trust_score", max_cells=bad_mc)
        raise AssertionError(f"atlas2d accepted non-int max_cells={bad_mc!r}")
    except TypeError:
        pass
    try:
        ffi.flip2d(cat, "anomaly_score", "trust_score", "75", "20", ["verdict==allow"], max_cells=bad_mc)
        raise AssertionError(f"flip2d accepted non-int max_cells={bad_mc!r}")
    except TypeError:
        pass
    try:
        ffi.export_html("atlas2d", cat, axis_x="anomaly_score", axis_y="trust_score", max_cells=bad_mc)
        raise AssertionError(f"export_html accepted non-int max_cells={bad_mc!r}")
    except TypeError:
        pass
fl_bounded = ffi.flip2d(
    cat,
    axis_x="anomaly_score",
    axis_y="trust_score",
    at_x="75",
    at_y="20",
    targets=["verdict==allow"],
    min_x="0",
    max_x="100",
    min_y="0",
    max_y="100",
    max_cells=1,
)
assert fl_bounded["ok"] is False and "cell" in fl_bounded["error"].lower(), fl_bounded
print("[m2] Python ctypes FFI verified (version=" + ffi.version + ")")
PY

cat > "$TMPDIR_M2/c_smoke.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

int main(void) {
    const char *ver = graphula_version();
    if (!ver || strlen(ver) == 0) {
        fprintf(stderr, "empty version\n");
        return 1;
    }
    const char *g = "{\"schema\":\"graphula/v1\",\"id\":\"c-abi-test\",\"title\":\"C ABI\",\"nodes\":[{\"id\":\"a\",\"expr\":{\"op\":\"const\",\"value\":\"42\"}}]}";
    char *res = graphula_validate_json(g);
    if (!res || strstr(res, "\"ok\":true") == NULL) {
        fprintf(stderr, "validate failed: %s\n", res ? res : "NULL");
        graphula_free_string(res);
        return 1;
    }
    graphula_free_string(res);
    return 0;
}
EOF

cc -Wall -Wextra -Werror \
  -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_M2/c_smoke.c" \
  -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" \
  -o "$TMPDIR_M2/c_smoke"
"$TMPDIR_M2/c_smoke"
echo "[m2] compiled C ABI executable verified (cc -Wall -Wextra -Werror)"

if command -v rustup >/dev/null 2>&1 && rustup target list --installed | grep -qx "wasm32-unknown-unknown"; then
  "$CARGO" build --quiet -p graphula-ffi --target wasm32-unknown-unknown
  echo "[m2] wasm32-unknown-unknown build verified"
else
  echo "[m2] note: wasm32-unknown-unknown target not installed on host; native C/Python FFI verified"
fi

echo "[m2] 7. discriminating failure checks (infeasible constraints -> exit 2, type mismatch -> exit 1)"
set +e
"$BIN" optimize fixtures/us-tax-2024.json \
  --axis pretax_401k --min 0 --max 23000 \
  --minimize total_tax --where "net_cash>=100000" \
  --param salary=42000 >/dev/null 2>&1
RC_INFEAS=$?
set -e
if [ "$RC_INFEAS" -ne 2 ]; then
  echo "FAIL: expected exit code 2 for infeasible optimize, got $RC_INFEAS" >&2
  exit 1
fi

if "$BIN" optimize fixtures/derived-categorization.json \
  --axis anomaly_score --min 0 --max 100 \
  --maximize composite_risk --where "verdict>=10" >/dev/null 2>&1; then
  echo "FAIL: numeric constraint on Sym node was unexpectedly accepted" >&2
  exit 1
fi

echo "[m2] PASS"
