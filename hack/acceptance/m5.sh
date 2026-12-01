#!/bin/sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

"$CARGO" build -p graphula-cli -p graphula-ffi --quiet
BIN="$ROOT/target/debug/graphula"

TMPDIR_M5="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M5"' EXIT

echo "[m5] 1. run exact 2D joint tuning on brand-impersonation (impersonation_threshold x visual_weight)"
"$BIN" tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold \
  --param-y visual_weight \
  --output verdict --positive impersonation \
  --objective f1 \
  --html "$TMPDIR_M5/brand-tune2d.html" \
  --json > "$TMPDIR_M5/tune2d.json"

echo "[m5] 2. verify exact area conservation, F1=1 optimum, direct CLI eval parity, and zero-CDN SVG heatmap"
PYTHONDONTWRITEBYTECODE=1 python3 - "$ROOT" "$BIN" "$TMPDIR_M5" <<'PY'
from fractions import Fraction
import json
import pathlib
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
cli_bin = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])

doc = json.loads((tmp / "tune2d.json").read_text(encoding="utf-8"))
assert doc["graph_id"] == "brand-impersonation-v1-synthetic", doc["graph_id"]
assert doc["axis_x"] == "impersonation_threshold" and doc["axis_y"] == "visual_weight"
assert Fraction(doc["total_area"]) == Fraction(7500), doc["total_area"]
assert doc["evaluated_records"] == 20 and doc["skipped_unlabeled"] == 0
assert doc["separating_lines_count"] == 11, doc["separating_lines_count"]
assert doc["cells_count"] == 22 and len(doc["cells"]) == 22

# Exact 2D area conservation: sum(cell.area) == (95 - 20) * (100 - 0) == 7500
area_sum = sum((Fraction(c["area"]) for c in doc["cells"]), Fraction(0))
assert area_sum == Fraction(7500), f"area conservation failed: {area_sum}"
frac_sum = sum((Fraction(c["area_fraction"]) for c in doc["cells"]), Fraction(0))
assert frac_sum == Fraction(1), f"area fraction sum failed: {frac_sum}"

# Optimal polygon achieves exact F1 = 1 (TP=8, FP=0, TN=10, FN=0)
best = doc["best"]
assert best is not None
assert (best["tp"], best["fp"], best["tn"], best["fn"]) == (8, 0, 10, 0), best
assert (best["unresolved"], best["outside_scope"]) == (1, 1), best
assert Fraction(best["f1"]) == Fraction(1), best
assert Fraction(best["fpr"]) == Fraction(0) and Fraction(best["recall"]) == Fraction(1), best
assert Fraction(doc["optimal_area_fraction"]) == Fraction(5329, 136125), doc["optimal_area_fraction"]
assert doc["optimal_cells_count"] == 1
assert len(doc["pareto_frontier"]) == 1

# Verify best.witness directly via `graphula eval` on every labeled record!
wx = best["witness"]["x"]
wy = best["witness"]["y"]
jsonl_lines = (root / "fixtures" / "brand-impersonation-labeled.jsonl").read_text(encoding="utf-8").splitlines()
tp = fp = tn = fn = unr = oos = 0
for line in jsonl_lines:
    if not line.strip():
        continue
    rec = json.loads(line)
    cmd = [cli_bin, "eval", str(root / "fixtures" / "brand-impersonation.json"), "--output", "verdict", "--json"]
    for ck, cv in rec.get("circumstances", {}).items():
        cmd.extend(["--circumstance", f"{ck}={cv}"])
    for pk, pv in rec.get("params", {}).items():
        cmd.extend(["--param", f"{pk}={'null' if pv is None else pv}"])
    cmd.extend(["--param", f"impersonation_threshold={wx}", "--param", f"visual_weight={wy}"])
    ev = json.loads(subprocess.check_output(cmd, text=True))
    out = ev["outputs"]["verdict"]
    truth_pos = rec["expected"]["verdict"] == "impersonation"
    if out["status"] == "determined":
        pred_pos = out["sym"] == "impersonation"
        if truth_pos and pred_pos:
            tp += 1
        elif not truth_pos and pred_pos:
            fp += 1
        elif not truth_pos and not pred_pos:
            tn += 1
        else:
            fn += 1
    elif out["status"] == "unresolved":
        unr += 1
    elif out["status"] == "outsideScope":
        oos += 1
assert (tp, fp, tn, fn, unr, oos) == (8, 0, 10, 0, 1, 1), (tp, fp, tn, fn, unr, oos)

# Verify zero-CDN interactive 2D SVG heatmap HTML
html = (tmp / "brand-tune2d.html").read_text(encoding="utf-8")
assert "<svg" in html and "<polygon" in html and "#facc15" in html
assert "brand-impersonation-v1-synthetic" in html
assert "http://" not in html and "https://" not in html

print("[m5] exact area conservation (7500), F1=1 optimum, direct CLI eval parity, and zero-CDN 2D heatmap verified")
PY

echo "[m5] 3. prove Python FFI tune2d + export_html(mode='tune2d') + float rejection"
PYTHONDONTWRITEBYTECODE=1 python3 - "$ROOT" "$TMPDIR_M5" <<'PY'
from fractions import Fraction
import json
import os
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
tmp = pathlib.Path(sys.argv[2])
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
debug_lib = root / "target" / "debug" / f"{prefix}graphula_ffi{ext}"
ffi = GraphulaFFI(lib_path=debug_lib)

cli_doc = json.loads((tmp / "tune2d.json").read_text(encoding="utf-8"))
graph = json.loads((root / "fixtures" / "brand-impersonation.json").read_text(encoding="utf-8"))
jsonl = (root / "fixtures" / "brand-impersonation-labeled.jsonl").read_text(encoding="utf-8")

res = ffi.tune2d(
    graph,
    "impersonation_threshold",
    "visual_weight",
    "verdict",
    "impersonation",
    jsonl=jsonl,
    objective="f1",
)
assert res["ok"] is True, res
assert res["cells_count"] == cli_doc["cells_count"] == 22
assert Fraction(res["total_area"]) == Fraction(7500)
assert Fraction(res["optimal_area_fraction"]) == Fraction(cli_doc["optimal_area_fraction"])
assert res["best"]["witness"] == cli_doc["best"]["witness"]
assert Fraction(res["best"]["f1"]) == Fraction(1)

# Verify witness via Python ffi.eval_point on all 20 records
wx = res["best"]["witness"]["x"]
wy = res["best"]["witness"]["y"]
for line in jsonl.splitlines():
    if not line.strip():
        continue
    rec = json.loads(line)
    params = dict(rec.get("params", {}))
    params["impersonation_threshold"] = wx
    params["visual_weight"] = wy
    ev = ffi.eval_point(graph, circumstances=rec.get("circumstances", {}), params=params, outputs=["verdict"])
    assert ev["ok"] is True
    out = ev["outputs"]["verdict"]
    if out["status"] == "determined":
        expected_pos = rec["expected"]["verdict"] == "impersonation"
        assert (out["sym"] == "impersonation") == expected_pos, (rec["id"], out)

# export_html mode="tune2d"
ht = ffi.export_html(
    "tune2d",
    graph,
    axis_x="impersonation_threshold",
    axis_y="visual_weight",
    output="verdict",
    positive="impersonation",
    jsonl=jsonl,
)
assert ht["ok"] is True and "<svg" in ht["html"] and "<polygon" in ht["html"]
assert "http://" not in ht["html"] and "https://" not in ht["html"]

# Strict float rejection at Python SDK boundary
try:
    ffi.tune2d(graph, "impersonation_threshold", "visual_weight", "verdict", "impersonation", jsonl=jsonl, min_x=20.5)
    raise AssertionError("tune2d(float) must raise TypeError")
except TypeError:
    pass

# Fail-closed max_cells overflow through FFI
ov = ffi.tune2d(
    graph,
    "impersonation_threshold",
    "visual_weight",
    "verdict",
    "impersonation",
    jsonl=jsonl,
    max_cells=5,
)
assert ov["ok"] is False and "cell limit" in ov["error"].lower(), ov

print("[m5] Python FFI tune2d, eval_point parity, export_html(tune2d), float rejection, and max_cells guard verified")
PY

echo "[m5] 4. compile and run C ABI test exercising graphula_tune2d_json (-Wall -Wextra -Werror)"
cat > "$TMPDIR_M5/c_m5.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

int main(void) {
    const char *graph =
        "{\"schema\":\"graphula/v1\",\"id\":\"c-m5\",\"title\":\"C M5\","
        "\"params\":[{\"name\":\"s1\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"s2\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"w\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"cut\",\"min\":\"0\",\"max\":\"100\",\"default\":\"60\"}],"
        "\"circumstances\":[],"
        "\"nodes\":[{\"id\":\"blend\",\"expr\":{\"op\":\"scale\",\"factor\":\"1/100\",\"expr\":{"
        "\"op\":\"add\","
        "\"lhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"w\"},\"rhs\":{\"op\":\"param\",\"name\":\"s1\"}},"
        "\"rhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"sub\",\"lhs\":{\"op\":\"const\",\"value\":\"100\"},\"rhs\":{\"op\":\"param\",\"name\":\"w\"}},\"rhs\":{\"op\":\"param\",\"name\":\"s2\"}}}}},"
        "{\"id\":\"v\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"cmp\",\"cmp\":\">=\","
        "\"lhs\":{\"op\":\"ref\",\"node\":\"blend\"},\"rhs\":{\"op\":\"param\",\"name\":\"cut\"}},"
        "\"then\":{\"op\":\"sym\",\"value\":\"yes\"},\"else\":{\"op\":\"sym\",\"value\":\"no\"}}}]}";
    char req[4096];
    snprintf(req, sizeof(req),
        "{\"graph\":%s,\"axis_x\":\"cut\",\"axis_y\":\"w\",\"output\":\"v\",\"positive\":\"yes\","
        "\"records\":["
        "{\"id\":\"p1\",\"params\":{\"s1\":\"85\",\"s2\":\"50\"},\"expected\":{\"v\":\"yes\"}},"
        "{\"id\":\"n1\",\"params\":{\"s1\":\"35\",\"s2\":\"90\"},\"expected\":{\"v\":\"no\"}}"
        "]}", graph);
    char *res = graphula_tune2d_json(req);
    if (!res || strstr(res, "\"ok\":true") == NULL || strstr(res, "\"f1\":\"1\"") == NULL
        || strstr(res, "\"total_area\":\"10000\"") == NULL) {
        fprintf(stderr, "unexpected tune2d response: %s\n", res ? res : "NULL");
        graphula_free_string(res);
        return 1;
    }
    graphula_free_string(res);
    printf("[m5] C ABI graphula_tune2d_json verified\n");
    return 0;
}
EOF

cc -Wall -Wextra -Werror -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_M5/c_m5.c" -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" -o "$TMPDIR_M5/c_m5"
"$TMPDIR_M5/c_m5"

echo "[m5] 5. discriminating failure checks: --max-cells overflow (exit != 0) and infeasible constraints (exit 2)"
if "$BIN" tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold \
  --param-y visual_weight \
  --max-cells 5 \
  --output verdict --positive impersonation >/dev/null 2>&1; then
  echo "FAIL: tune2d accepted --max-cells 5 instead of failing closed" >&2
  exit 1
fi

set +e
"$BIN" tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold \
  --param-y visual_weight --min-y 0 --max-y 30 \
  --output verdict --positive impersonation \
  --max-fpr 0 --min-recall 1 >/dev/null 2>&1
INFEAS_RC=$?
set -e
if [ "$INFEAS_RC" -ne 2 ]; then
  echo "FAIL: expected infeasible tune2d exit code 2, got $INFEAS_RC" >&2
  exit 1
fi

echo "[m5] PASS"
