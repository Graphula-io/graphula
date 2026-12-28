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

"$CARGO" build -p graphula-cli -p graphula-ffi --quiet
BIN="$ROOT/target/debug/graphula"

TMPDIR_M4="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M4"' EXIT
trap 'exit 130' INT TERM

echo "[m4] 1. validate clean-room brand-impersonation v1 and v2 fixtures"
"$BIN" validate fixtures/brand-impersonation.json >/dev/null
"$BIN" validate fixtures/brand-impersonation-v2.json >/dev/null

echo "[m4] 2. prove ground-truth calibrate + branch blame + error forensics + v1->v2 comparison"
"$BIN" calibrate fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --compare fixtures/brand-impersonation-v2.json \
  --output verdict --positive impersonation \
  --json > "$TMPDIR_M4/cal.json"

echo "[m4] 3. prove exact continuous 1D tuning on BOTH threshold (Pareto frontier) and feature weight (breaks Pareto frontier)"
"$BIN" tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param impersonation_threshold \
  --output verdict --positive impersonation \
  --objective recall --max-fpr 0 \
  --html "$TMPDIR_M4/tune-threshold.html" \
  --json > "$TMPDIR_M4/tune-threshold.json"

"$BIN" tune fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param visual_weight \
  --output verdict --positive impersonation \
  --objective f1 \
  --html "$TMPDIR_M4/tune-weight.html" \
  --json > "$TMPDIR_M4/tune-weight.json"

echo "[m4] 4. prove plain-English explain on borderline false positive and verified-owner override"
"$BIN" explain fixtures/brand-impersonation.json \
  --param visual_similarity=44 --param lexical_similarity=86 --param login_form_score=72 \
  --param domain_age_days=45 --param cert_age_days=12 --param hosting_trust=15 \
  --output composite_risk --output verdict --target "verdict==benign" --step 1 \
  --json > "$TMPDIR_M4/explain-border.json"

"$BIN" explain fixtures/brand-impersonation.json \
  --circumstance allowlist_status=verified_owner \
  --param visual_similarity=98 --param lexical_similarity=99 --param login_form_score=95 \
  --output verdict --json > "$TMPDIR_M4/explain-locked.json"

echo "[m4] 5. verify exact numerical invariants and zero-CDN step-curve HTML"
python3 -I -B - "$TMPDIR_M4" <<'PY'
from fractions import Fraction
import json, pathlib, sys

tmp = pathlib.Path(sys.argv[1])

cal = json.loads((tmp / "cal.json").read_text(encoding="utf-8"))
p = cal["primary"]
assert p["labeled_records"] == 20 and p["determined_records"] == 18, p
assert p["unresolved_records"] == 1 and p["outside_scope_records"] == 1, p
assert p["binary"]["tp"] == 8 and p["binary"]["fp"] == 1 and p["binary"]["tn"] == 9 and p["binary"]["fn"] == 0, p["binary"]
assert any(b["branch_id"] == "verdict:impersonation_cut" and b["fp"] == 1 for b in p["branch_blame"]), p["branch_blame"]
near_fp = [e for e in p["error_forensics"] if e["id"] == "cand-09"]
assert len(near_fp) == 1 and near_fp[0]["margin_class"] == "near_miss", p["error_forensics"]

cmp = cal["comparison"]
gb = cmp["graph_b"]
assert gb["binary"]["tp"] == 8 and gb["binary"]["fp"] == 0 and gb["binary"]["tn"] == 10 and gb["binary"]["fn"] == 0, gb["binary"]
assert Fraction(gb["binary"]["f1"]) == Fraction(1), gb["binary"]
assert cmp["fixed_ids"] == ["cand-09"] and cmp["regressed_ids"] == [], cmp
assert cmp["fp_delta"] == -1 and cmp["fn_delta"] == 0, cmp

tt = json.loads((tmp / "tune-threshold.json").read_text(encoding="utf-8"))
assert tt["best"]["interval"] == "(64.75, 67.6]", tt["best"]
assert Fraction(tt["best"]["fpr"]) == Fraction(0), tt["best"]
assert Fraction(tt["best"]["recall"]) == Fraction(7, 8), tt["best"]
assert len(tt["pareto_frontier"]) == 2, tt["pareto_frontier"]

tw = json.loads((tmp / "tune-weight.json").read_text(encoding="utf-8"))
assert tw["best"]["interval"] == "(16300/231, 100]", tw["best"]
assert Fraction(tw["best"]["witness"]) == Fraction(19700, 231), tw["best"]
assert Fraction(tw["best"]["f1"]) == Fraction(1), tw["best"]
assert tw["best"]["left_flip_ids"] == ["cand-09"], tw["best"]

for fname in ("tune-threshold.html", "tune-weight.html"):
    html = (tmp / fname).read_text(encoding="utf-8")
    assert "<svg" in html and "brand-impersonation-v1-synthetic" in html, fname
    assert "http://" not in html and "https://" not in html, fname

ex_b = json.loads((tmp / "explain-border.json").read_text(encoding="utf-8"))
assert ex_b["stability"] == "borderline", ex_b
assert ex_b["recommendation"] is not None and ex_b["recommendation"]["actionable_target"] is not None, ex_b

ex_l = json.loads((tmp / "explain-locked.json").read_text(encoding="utf-8"))
assert ex_l["stability"] == "locked_by_override", ex_l

print("[m4] all calibrate, threshold/weight tune, Pareto, explain, and HTML assertions passed")
PY

echo "[m4] 6. negative check: labeled JSONL with raw float must fail closed"
printf '{"id":"bad","params":{"visual_similarity":75.5},"expected":{"verdict":"impersonation"}}\n' > "$TMPDIR_M4/bad.jsonl"
if "$BIN" calibrate fixtures/brand-impersonation.json --input "$TMPDIR_M4/bad.jsonl" --output verdict >/dev/null 2>&1; then
  echo "FAIL: calibrate accepted floating-point JSONL literal" >&2
  exit 1
fi

echo "[m4] 7. prove Python GraphBuilder DSL + full FFI parity end-to-end"
python3 -I -B - "$ROOT" <<'PY'
from decimal import Decimal
from fractions import Fraction
import json, pathlib, sys

root = pathlib.Path(sys.argv[1])
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import (
    GraphBuilder, GraphulaFFI, exact, sym, first_match, tag_if, set_union,
    circumstance_eq
)

# Reject raw float at Python SDK boundary
try:
    exact(70.5)
    raise AssertionError("exact(float) must raise TypeError")
except TypeError:
    pass

g = GraphBuilder("dsl-brand-smoke", "DSL Brand Smoke", domain="brand-detection-synthetic")
vis = g.param("visual_sim", min=0, max=100, default=50)
lex = g.param("lexical_sim", min=0, max=100, default=50)
w = g.param("visual_weight", min=0, max=100, default=50)
cut = g.param("cutoff", min=20, max=90, default=65)
g.circumstance("allowlist", ["none", "owner"], default="none")

blend = g.node("blend", Fraction(1, 100) * (w * vis + (100 - w) * lex))
g.node("tags", set_union(tag_if(vis >= 75, "high_visual"), tag_if(lex >= 75, "high_lexical")))
g.node(
    "verdict",
    first_match(
        [
            ("owner", circumstance_eq("allowlist", "owner"), sym("benign")),
            ("impersonation", blend >= cut, sym("impersonation")),
        ],
        sym("benign"),
        label="verdict",
    ),
    description="Synthetic DSL lookalike verdict",
)

ffi = GraphulaFFI()
assert ffi.validate(g)["ok"] is True

rows = [
    {"id": "p1", "params": {"visual_sim": 90, "lexical_sim": 60}, "expected": {"verdict": "impersonation"}},
    {"id": "p2", "params": {"visual_sim": 80, "lexical_sim": 56}, "expected": {"verdict": "impersonation"}},
    {"id": "n1", "params": {"visual_sim": 45, "lexical_sim": 88}, "expected": {"verdict": "benign"}},
    {"id": "n2", "params": {"visual_sim": 20, "lexical_sim": 30}, "expected": {"verdict": "benign"}},
]
cal = ffi.calibrate(g, "verdict", records=rows, positive="impersonation")
assert cal["ok"] is True and cal["primary"]["binary"]["fp"] == 1, cal

tw = ffi.tune(g, "visual_weight", "verdict", "impersonation", records=rows, objective="f1")
assert tw["ok"] is True and Fraction(tw["best"]["f1"]) == Fraction(1), tw

# Also verify real brand-impersonation fixtures through FFI tune + transition + batch + export_html
v1 = json.loads((root / "fixtures" / "brand-impersonation.json").read_text(encoding="utf-8"))
v2 = json.loads((root / "fixtures" / "brand-impersonation-v2.json").read_text(encoding="utf-8"))
jsonl_text = (root / "fixtures" / "brand-impersonation-labeled.jsonl").read_text(encoding="utf-8")

tr = ffi.transition(
    v1,
    v2,
    axis="visual_similarity",
    params={"lexical_similarity": 86, "login_form_score": 72, "domain_age_days": 45, "cert_age_days": 12, "hosting_trust": 15},
    outputs=["composite_risk", "verdict"],
)
assert tr["ok"] is True and Fraction(tr["sym_flip_fractions"]["verdict"]) > 0, tr

br = ffi.batch(v1, jsonl=jsonl_text, compare_graph=v2, outputs=["verdict"])
assert br["ok"] is True and br["drifted_records"] >= 1, br

ht = ffi.export_html("tune", v1, axis="visual_weight", output="verdict", positive="impersonation", jsonl=jsonl_text)
assert ht["ok"] is True and "<svg" in ht["html"] and "https://" not in ht["html"], ht

derived = json.loads((root / "fixtures" / "derived-categorization.json").read_text(encoding="utf-8"))
opt2d = ffi.optimize2d(
    derived,
    "anomaly_score",
    "trust_score",
    "composite_risk",
    "maximize",
    constraints=["verdict==review"],
    outputs=["composite_risk", "verdict"],
)
assert opt2d["ok"] is True and opt2d["best"] is not None, opt2d
assert Fraction(opt2d["best"]["objective_value"]) == Fraction(65), opt2d["best"]

for bad_kwargs in ({"min_x": 0.5}, {"max_cells": True}, {"max_cells": "10"}):
    try:
        ffi.optimize2d(derived, "anomaly_score", "trust_score", "composite_risk", "maximize", **bad_kwargs)
        raise AssertionError(f"optimize2d must reject {bad_kwargs}")
    except TypeError:
        pass

ht3d = ffi.export_html(
    "atlas2d_3d",
    derived,
    axis_x="anomaly_score",
    axis_y="trust_score",
    z_output="composite_risk",
    outputs=["verdict"],
)
assert ht3d["ok"] is True and "#version 300 es" in ht3d["html"] and "atlas2d_3d" in ht3d["html"], ht3d
assert "http://" not in ht3d["html"] and "https://" not in ht3d["html"]

t3d = ffi.export_html(
    "tune2d_3d",
    v1,
    axis_x="impersonation_threshold",
    axis_y="visual_weight",
    output="verdict",
    positive="impersonation",
    jsonl=jsonl_text,
)
assert t3d["ok"] is True and "#version 300 es" in t3d["html"] and "tune2d_3d" in t3d["html"], t3d
assert "http://" not in t3d["html"] and "https://" not in t3d["html"]

print("[m4] Python GraphBuilder DSL + full FFI parity verified")
PY

echo "[m4] 8. compile and run C ABI test exercising new M4 endpoints with -Wall -Wextra -Werror"
cat > "$TMPDIR_M4/c_m4.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

int main(void) {
    const char *graph =
        "{\"schema\":\"graphula/v1\",\"id\":\"c-m4\",\"title\":\"C M4\","
        "\"params\":[{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"cut\",\"min\":\"0\",\"max\":\"100\",\"default\":\"60\"}],"
        "\"circumstances\":[],"
        "\"nodes\":[{\"id\":\"v\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"cmp\",\"cmp\":\">=\","
        "\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"param\",\"name\":\"cut\"}},"
        "\"then\":{\"op\":\"sym\",\"value\":\"yes\"},\"else\":{\"op\":\"sym\",\"value\":\"no\"}}}]}";
    char req[2048];
    snprintf(req, sizeof(req),
        "{\"graph\":%s,\"axis\":\"cut\",\"output\":\"v\",\"positive\":\"yes\","
        "\"records\":[{\"id\":\"r1\",\"params\":{\"x\":\"80\"},\"expected\":{\"v\":\"yes\"}},"
        "{\"id\":\"r2\",\"params\":{\"x\":\"40\"},\"expected\":{\"v\":\"no\"}}]}", graph);
    char *res = graphula_tune_json(req);
    if (!res || strstr(res, "\"ok\":true") == NULL || strstr(res, "\"interval\":\"(40, 80]\"") == NULL) {
        fprintf(stderr, "unexpected tune response: %s\n", res ? res : "NULL");
        graphula_free_string(res);
        return 1;
    }
    graphula_free_string(res);

    char ex_req[2048];
    snprintf(ex_req, sizeof(ex_req),
        "{\"graph\":%s,\"params\":{\"x\":\"58\"},\"outputs\":[\"v\"],\"targets\":[\"v==yes\"],\"step\":\"1\"}", graph);
    char *ex = graphula_explain_json(ex_req);
    if (!ex || strstr(ex, "\"ok\":true") == NULL || strstr(ex, "\"stability\":\"borderline\"") == NULL) {
        fprintf(stderr, "unexpected explain response: %s\n", ex ? ex : "NULL");
        graphula_free_string(ex);
        return 1;
    }
    graphula_free_string(ex);
    printf("[m4] C ABI tune + explain verified\n");
    return 0;
}
EOF

cc -Wall -Wextra -Werror -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_M4/c_m4.c" -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" -o "$TMPDIR_M4/c_m4"
"$TMPDIR_M4/c_m4"

echo "[m4] PASS"
