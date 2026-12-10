#!/bin/sh
# M9 acceptance: exact 1D rational line search, deterministic descent with directional
# optimality certificate on a four-parameter pack, and the documented O(n^d) limit
# (docs/design/m9-exact-line-search.md).
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

unset GRAPHULA_CHECK_SEED GRAPHULA_CHECK_CASES GRAPHULA_CHECK_MUTANT

TMPDIR_M9="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M9"' EXIT
trap 'exit 130' INT TERM

echo "[m9] 1. M9.1 differential directional line-search tests (coordinate parity + P10/P11 + NonAffineSweep)"
"$CARGO" test -p graphula-core --test differential_tune -- --nocapture

echo "[m9] 2. build CLI and FFI libraries"
"$CARGO" build -p graphula-cli -p graphula-ffi --quiet
BIN="$ROOT/target/debug/graphula"

echo "[m9] 3. M9.1 CLI coordinate parity, diagonal sweep, and bilinear NonAffineSweep refusal"
echo "[m9] 4. M9.2 four-parameter descent: step == standalone line search, certificate, determinism, FFI parity"
echo "[m9] 5. M9.3 scope label in descent report and documented limit in limitations.md & concepts.md"
python3 -I -B - "$ROOT" "$BIN" "$TMPDIR_M9" <<'PY'
from fractions import Fraction
import json
import os
import pathlib
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
cli = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])


def run_cli(args, expect_codes=(0,)):
    proc = subprocess.run([cli] + args, capture_output=True, text=True, check=False)
    if proc.returncode not in expect_codes:
        raise AssertionError(
            f"CLI exited {proc.returncode} (expected {expect_codes}): {' '.join(args)}\n"
            f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )
    return proc


def frac(s):
    return None if s is None else Fraction(str(s))


def obj_key(ev, objective="f1"):
    if objective == "f1":
        v = frac(ev["f1"])
        return (0, -v) if v is not None else (1, Fraction(0))
    if objective == "cost":
        return (0, frac(ev["weighted_cost"]))
    raise AssertionError(f"unsupported objective {objective}")


# --- M9.1 CLI checks ---
brand_graph = str(root / "fixtures" / "brand-impersonation.json")
brand_corpus = str(root / "fixtures" / "brand-impersonation-labeled.jsonl")

t1_raw = run_cli([
    "tune", brand_graph, "--input", brand_corpus,
    "--param", "visual_weight", "--min", "0", "--max", "100",
    "--output", "verdict", "--positive", "impersonation", "--json",
]).stdout
tl_raw = run_cli([
    "tune", brand_graph, "--input", brand_corpus,
    "--direction", "visual_weight=1", "--origin", "visual_weight=0",
    "--min", "0", "--max", "100",
    "--output", "verdict", "--positive", "impersonation", "--json",
]).stdout
t1 = json.loads(t1_raw)
tl = json.loads(tl_raw)
assert tl["intervals"] == t1["intervals"], "CLI coordinate-direction intervals diverged from tune --param"
assert tl["best"] == t1["best"], "CLI coordinate-direction best diverged from tune --param"
assert tl["pareto_frontier"] == t1["pareto_frontier"], "CLI coordinate-direction frontier diverged"
assert tl["best_point"] == {"visual_weight": t1["best"]["witness"]}, tl["best_point"]

# Bilinear product a * b must fail closed with NonAffineSweep along a=1,b=1 and succeed along a=1.
bilinear_graph = tmp / "bilinear.json"
bilinear_graph.write_text(json.dumps({
    "schema": "graphula/v1",
    "id": "m9-bilinear-test",
    "title": "Bilinear Refusal Test",
    "params": [
        {"name": "a", "unit": "x", "min": "0", "max": "10", "default": "5"},
        {"name": "b", "unit": "x", "min": "0", "max": "10", "default": "5"},
    ],
    "circumstances": [],
    "nodes": [{
        "id": "verdict",
        "expr": {
            "op": "when",
            "cond": {
                "op": "cmp", "cmp": ">=",
                "lhs": {"op": "mul", "lhs": {"op": "param", "name": "a"}, "rhs": {"op": "param", "name": "b"}},
                "rhs": {"op": "const", "value": "25"},
            },
            "then": {"op": "sym", "value": "yes"},
            "else": {"op": "sym", "value": "no"},
        },
    }],
}), encoding="utf-8")
bilinear_data = tmp / "bilinear.jsonl"
bilinear_data.write_text(
    json.dumps({"id": "r1", "params": {}, "circumstances": {}, "expected": {"verdict": "yes"}}) + "\n",
    encoding="utf-8",
)
bad_proc = run_cli([
    "tune", str(bilinear_graph), "--input", str(bilinear_data),
    "--direction", "a=1,b=1", "--origin", "a=5,b=5",
    "--output", "verdict", "--positive", "yes", "--json",
], expect_codes=(1,))
assert "non-affine" in bad_proc.stderr.lower() or "nonaffine" in bad_proc.stderr.lower(), bad_proc.stderr
ok_coord = json.loads(run_cli([
    "tune", str(bilinear_graph), "--input", str(bilinear_data),
    "--direction", "a=1", "--origin", "a=5,b=5",
    "--output", "verdict", "--positive", "yes", "--json",
]).stdout)
assert ok_coord["best"] is not None, "coordinate sweep fixing b=5 should remain affine and succeed"

# --- M9.2 four-parameter pack descent checks ---
ms_graph = str(root / "fixtures" / "multi-signal-scoring.json")
ms_corpus = str(root / "fixtures" / "multi-signal-scoring-labeled.jsonl")
params_arg = "weight_a,weight_b,weight_c,alert_threshold"

# Run descent twice with the same seed and once with a different seed.
common_args = [
    "descent", ms_graph, "--input", ms_corpus,
    "--params", params_arg,
    "--directions", "coordinate+diagonal",
    "--seed", "42", "--restarts", "3", "--max-iters", "30",
    "--output", "verdict", "--positive", "alert",
]
d1_json_text = run_cli(common_args + ["--json"]).stdout
d2_json_text = run_cli(common_args + ["--json"]).stdout
assert d1_json_text == d2_json_text, "same seed must yield byte-for-byte identical descent output"

d_diff_seed = json.loads(run_cli([
    "descent", ms_graph, "--input", ms_corpus,
    "--params", params_arg,
    "--directions", "coordinate+diagonal",
    "--seed", "99", "--restarts", "3", "--max-iters", "30",
    "--output", "verdict", "--positive", "alert", "--json",
]).stdout)
d1 = json.loads(d1_json_text)
assert d1["restarts"][0]["start_point"] != d_diff_seed["restarts"][0]["start_point"], (
    "different seeds should draw distinct start points"
)

assert d1["params"] == ["weight_a", "weight_b", "weight_c", "alert_threshold"]
assert len(d1["directions"]) == 16, f"expected 16 coordinate+diagonal directions, got {len(d1['directions'])}"
assert d1["certificate"]["certified"] is True
assert d1["certificate"]["status"] == "certified_directional_optimum"
assert d1["final_point"] is not None and d1["final_eval"] is not None
assert d1["final_eval"]["unresolved"] == 1 and d1["final_eval"]["outside_scope"] == 1

# Independently read the exact box bounds from multi-signal-scoring.json and derive [t_lo, t_hi].
ms_doc = json.loads(pathlib.Path(ms_graph).read_text(encoding="utf-8"))
ms_bounds = {
    p["name"]: (Fraction(p["min"]), Fraction(p["max"]))
    for p in ms_doc["params"]
    if p["name"] in d1["params"]
}
assert len(ms_bounds) == 4, ms_bounds


def indep_box_line_bounds(origin, direction, bounds):
    t_lo = None
    t_hi = None
    for k, d_raw in direction.items():
        d = Fraction(d_raw)
        if d == 0:
            continue
        p0 = Fraction(origin[k])
        lo_k, hi_k = bounds[k]
        a = (lo_k - p0) / d
        b = (hi_k - p0) / d
        k_lo, k_hi = (a, b) if d > 0 else (b, a)
        t_lo = k_lo if t_lo is None else max(t_lo, k_lo)
        t_hi = k_hi if t_hi is None else min(t_hi, k_hi)
    assert t_lo is not None and t_hi is not None and t_lo <= t_hi
    return (t_lo, t_hi)


# Verify per-restart trajectory continuity and EVERY accepted step across ALL restarts
# against a standalone `graphula tune --direction` call WITHOUT --min/--max (exercising default box bounds).
verified_steps = 0
for restart in d1["restarts"]:
    steps = restart["steps"]
    if not steps:
        assert restart["final_point"] == restart["start_point"], restart
    else:
        assert steps[0]["from"] == restart["start_point"], (
            f"restart {restart['restart_index']} step 0 origin != start_point"
        )
        for prev_s, next_s in zip(steps, steps[1:]):
            assert prev_s["to"] == next_s["from"], (
                f"trajectory discontinuity between step {prev_s['step_index']} and {next_s['step_index']}"
            )
        assert steps[-1]["to"] == restart["final_point"], (
            f"restart {restart['restart_index']} last step target != final_point"
        )
    for step in steps:
        exp_lo, exp_hi = indep_box_line_bounds(step["from"], step["direction"], ms_bounds)
        assert (Fraction(step["t_lo"]), Fraction(step["t_hi"])) == (exp_lo, exp_hi), (
            f"step bounds ({step['t_lo']}, {step['t_hi']}) != independent ({exp_lo}, {exp_hi})"
        )
        dir_arg = ",".join(f"{k}={v}" for k, v in sorted(step["direction"].items()))
        orig_arg = ",".join(f"{k}={v}" for k, v in sorted(step["from"].items()))
        standalone = json.loads(run_cli([
            "tune", ms_graph, "--input", ms_corpus,
            "--direction", dir_arg, "--origin", orig_arg,
            "--output", "verdict", "--positive", "alert", "--json",
        ]).stdout)
        assert (Fraction(standalone["lo"]), Fraction(standalone["hi"])) == (exp_lo, exp_hi), (
            f"standalone default box bounds ({standalone['lo']}, {standalone['hi']}) != ({exp_lo}, {exp_hi})"
        )
        assert standalone["best"] is not None, f"standalone line search infeasible at step {step}"
        assert standalone["best"]["witness"] == step["t_star"], (
            f"step t_star {step['t_star']} != standalone {standalone['best']['witness']}"
        )
        assert standalone["best"]["interval"] == step["interval"], (
            f"step interval {step['interval']} != standalone {standalone['best']['interval']}"
        )
        assert standalone["best_point"] == step["to"], (
            f"step to {step['to']} != standalone {standalone['best_point']}"
        )
        assert obj_key(step["after"]) < obj_key(step["before"]), (
            f"accepted step did not strictly improve objective: {step['before']} -> {step['after']}"
        )
        verified_steps += 1
assert verified_steps >= 3, f"expected multi-step 4-parameter descent, only verified {verified_steps} steps"

# Independently verify the optimality certificate at final_point for EVERY searched direction.
final_pt = d1["final_point"]
final_ev = d1["final_eval"]
cert = d1["certificate"]
assert cert["verified_at"] == final_pt
assert len(cert["directions_checked"]) == len(d1["directions"])
assert [c["direction_index"] for c in cert["directions_checked"]] == list(range(len(d1["directions"]))), (
    "certificate directions_checked indices do not cover 0..M-1 in order"
)
assert [c["direction"] for c in cert["directions_checked"]] == d1["directions"], (
    "certificate directions_checked do not match d1['directions']"
)
for chk in cert["directions_checked"]:
    assert chk["improves_objective"] is False
    exp_lo, exp_hi = indep_box_line_bounds(final_pt, chk["direction"], ms_bounds)
    assert (Fraction(chk["t_lo"]), Fraction(chk["t_hi"])) == (exp_lo, exp_hi), (
        f"cert bounds ({chk['t_lo']}, {chk['t_hi']}) != independent ({exp_lo}, {exp_hi})"
    )
    dir_arg = ",".join(f"{k}={v}" for k, v in sorted(chk["direction"].items()))
    orig_arg = ",".join(f"{k}={v}" for k, v in sorted(final_pt.items()))
    standalone = json.loads(run_cli([
        "tune", ms_graph, "--input", ms_corpus,
        "--direction", dir_arg, "--origin", orig_arg,
        "--output", "verdict", "--positive", "alert", "--json",
    ]).stdout)
    assert (Fraction(standalone["lo"]), Fraction(standalone["hi"])) == (exp_lo, exp_hi)
    assert len(standalone["intervals"]) == chk["intervals_count"]
    if standalone["best"] is not None:
        assert not (obj_key(standalone["best"]) < obj_key(final_ev)), (
            f"certificate violated along {chk['direction']}: {standalone['best']} beats {final_ev}"
        )

# Verify held-out evaluation matches standalone `calibrate` at final_point (including unresolved & outsideScope).
lines = [ln for ln in pathlib.Path(ms_corpus).read_text(encoding="utf-8").splitlines() if ln.strip()]
train_path = tmp / "train.jsonl"
ho_path = tmp / "heldout.jsonl"
train_path.write_text("\n".join(lines[:22]) + "\n", encoding="utf-8")
ho_path.write_text("\n".join(lines[22:]) + "\n", encoding="utf-8")
d_ho = json.loads(run_cli([
    "descent", ms_graph, "--input", str(train_path),
    "--held-out", str(ho_path),
    "--params", params_arg, "--directions", "coordinate",
    "--seed", "42", "--restarts", "2",
    "--output", "verdict", "--positive", "alert", "--json",
]).stdout)
assert d_ho["held_out"] is not None
ho_patched = tmp / "heldout_fixed.jsonl"
patched_rows = []
for ln in lines[22:]:
    row = json.loads(ln)
    for k, v in d_ho["final_point"].items():
        row["params"][k] = v
    patched_rows.append(json.dumps(row, separators=(",", ":")))
ho_patched.write_text("\n".join(patched_rows) + "\n", encoding="utf-8")
cal = json.loads(run_cli([
    "calibrate", ms_graph, "--input", str(ho_patched),
    "--output", "verdict", "--positive", "alert", "--json",
]).stdout)["primary"]
for field in ("tp", "fp", "tn", "fn"):
    assert d_ho["held_out"][field] == cal["binary"][field], (
        f"held-out {field} mismatch: descent={d_ho['held_out']} vs calibrate={cal['binary']}"
    )
assert d_ho["held_out"]["unresolved"] == cal["unresolved_records"] == 1, (d_ho["held_out"], cal)
assert d_ho["held_out"]["outside_scope"] == cal["outside_scope_records"] == 1, (d_ho["held_out"], cal)
assert d_ho["held_out"]["determined_records"] == cal["determined_records"], (d_ho["held_out"], cal)
assert d_ho["held_out"]["labeled_records"] == cal["labeled_records"], (d_ho["held_out"], cal)

# Verify infeasible --min-margin > 1/2 exits 2 cleanly.
infeas_proc = run_cli([
    "descent", ms_graph, "--input", ms_corpus,
    "--params", params_arg, "--seed", "0", "--restarts", "1",
    "--min-margin", "3/5", "--output", "verdict", "--positive", "alert", "--json",
], expect_codes=(2,))
infeas = json.loads(infeas_proc.stdout)
assert infeas["final_point"] is None and infeas["certificate"]["certified"] is False
assert infeas["certificate"]["status"] == "infeasible"

# --- M9.3 scope label & documentation checks ---
expected_label = "optimal along the searched directions"
assert expected_label in d1["scope_label"], d1["scope_label"]
assert expected_label in d1["certificate"]["scope_label"], d1["certificate"]["scope_label"]
assert "not a global optimum" in d1["scope_label"], d1["scope_label"]

d1_text = run_cli(common_args).stdout
assert expected_label in d1_text, f"text descent output missing scope label:\n{d1_text}"
assert "not a global optimum" in d1_text, f"text descent output missing global-optimum limit:\n{d1_text}"

for doc_rel in ("docs/user/limitations.md", "docs/user/concepts.md"):
    text = (root / doc_rel).read_text(encoding="utf-8").lower()
    assert "2d slice" in text and "exact" in text, f"{doc_rel} missing exact line/2D slice statement"
    assert "global optimum" in text and "more than two parameters" in text, (
        f"{doc_rel} missing non-global-optimum over >2 parameters statement"
    )
    assert "o(n^d)" in text, f"{doc_rel} missing O(n^d) explanation"

# --- Python ctypes FFI parity (pinned to freshly built debug cdylib) + strict float/bool/str checks ---
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")
ms_graph_text = pathlib.Path(ms_graph).read_text(encoding="utf-8")
ms_corpus_text = pathlib.Path(ms_corpus).read_text(encoding="utf-8")
brand_graph_text = pathlib.Path(brand_graph).read_text(encoding="utf-8")
brand_corpus_text = pathlib.Path(brand_corpus).read_text(encoding="utf-8")

ffi_tl = ffi.tune_line(
    brand_graph_text,
    {"visual_weight": "1"},
    "verdict",
    "impersonation",
    jsonl=brand_corpus_text,
    origin={"visual_weight": "0"},
    min_val="0",
    max_val="100",
)
assert ffi_tl["ok"] is True
assert len(ffi_tl["intervals"]) == len(tl["intervals"])
common_iv_fields = (
    "index", "interval", "width", "margin", "witness",
    "tp", "fp", "tn", "fn", "precision", "recall", "fpr", "fnr",
    "accuracy", "f1", "weighted_cost", "feasible", "left_flip_ids", "right_flip_ids",
)
for f_iv, c_iv in zip(ffi_tl["intervals"], tl["intervals"]):
    for k in common_iv_fields:
        assert f_iv[k] == c_iv[k], f"FFI tune_line interval {k} mismatch: {f_iv[k]} vs {c_iv[k]}"
for k in common_iv_fields:
    assert ffi_tl["best"][k] == tl["best"][k], f"FFI tune_line best {k} mismatch"
assert ffi_tl["best_point"] == tl["best_point"]

ffi_d = ffi.descent(
    ms_graph_text,
    ["weight_a", "weight_b", "weight_c", "alert_threshold"],
    "verdict",
    "alert",
    jsonl=ms_corpus_text,
    directions_preset="coordinate+diagonal",
    seed=42,
    restarts=3,
    max_iters=30,
)
assert ffi_d["ok"] is True
assert ffi_d["final_point"] == d1["final_point"], (ffi_d["final_point"], d1["final_point"])
assert ffi_d["certificate"] == d1["certificate"]
assert ffi_d["scope_label"] == d1["scope_label"]

for bad_call in (
    lambda: ffi.tune_line(brand_graph_text, {"visual_weight": 1.5}, "verdict", "impersonation", jsonl=brand_corpus_text),
    lambda: ffi.tune_line(brand_graph_text, {"visual_weight": "1"}, "verdict", "impersonation", jsonl=brand_corpus_text, folds=True),
    lambda: ffi.descent(ms_graph_text, ["weight_a"], "verdict", "alert", jsonl=ms_corpus_text, seed=True),
    lambda: ffi.descent(ms_graph_text, ["weight_a"], "verdict", "alert", jsonl=ms_corpus_text, min_margin=0.05),
    lambda: ffi.descent(ms_graph_text, "weight_a", "verdict", "alert", jsonl=ms_corpus_text),
):
    try:
        bad_call()
    except TypeError:
        pass
    else:
        raise AssertionError("expected TypeError for float/bool/bare-str argument in Python FFI")

print(
    f"[m9]    verified coordinate parity, bilinear NonAffineSweep refusal, "
    f"{verified_steps} 4-param descent steps == standalone tune_line (independent box bounds), "
    f"{len(cert['directions_checked'])}/16 certified directions at final_point (F1={final_ev['f1']}), "
    f"seed determinism, held-out calibrate parity (incl. unresolved/outsideScope), "
    f"FFI tune_line/descent parity + strict TypeError checks, and M9.3 docs/labels"
)
PY

echo "[m9] 6. C ABI header compile and smoke check (graphula_tune_line_json, graphula_descent_json)"
cat > "$TMPDIR_M9/c_m9.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

int main(void) {
    const char *graph =
        "{\"schema\":\"graphula/v1\",\"id\":\"c-m9\",\"title\":\"C M9\","
        "\"params\":["
        "{\"name\":\"w1\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"w2\",\"min\":\"0\",\"max\":\"100\",\"default\":\"50\"},"
        "{\"name\":\"s1\",\"default\":\"50\"},"
        "{\"name\":\"s2\",\"default\":\"50\"}"
        "],"
        "\"circumstances\":[],"
        "\"nodes\":["
        "{\"id\":\"score\",\"expr\":{\"op\":\"add\","
        "\"lhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"w1\"},\"rhs\":{\"op\":\"param\",\"name\":\"s1\"}},"
        "\"rhs\":{\"op\":\"mul\",\"lhs\":{\"op\":\"param\",\"name\":\"w2\"},\"rhs\":{\"op\":\"param\",\"name\":\"s2\"}}}},"
        "{\"id\":\"v\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"cmp\",\"cmp\":\">=\","
        "\"lhs\":{\"op\":\"ref\",\"node\":\"score\"},\"rhs\":{\"op\":\"const\",\"value\":\"5000\"}},"
        "\"then\":{\"op\":\"sym\",\"value\":\"yes\"},\"else\":{\"op\":\"sym\",\"value\":\"no\"}}}]}";
    const char *recs =
        "[{\"id\":\"p1\",\"params\":{\"s1\":\"80\",\"s2\":\"20\"},\"expected\":{\"v\":\"yes\"}},"
        "{\"id\":\"n1\",\"params\":{\"s1\":\"20\",\"s2\":\"80\"},\"expected\":{\"v\":\"no\"}}]";
    char req_line[4096];
    snprintf(req_line, sizeof(req_line),
        "{\"graph\":%s,\"direction\":{\"w1\":\"1\",\"w2\":\"-1\"},"
        "\"origin\":{\"w1\":\"50\",\"w2\":\"50\"},\"output\":\"v\",\"positive\":\"yes\","
        "\"records\":%s}", graph, recs);
    char *r1 = graphula_tune_line_json(req_line);
    if (!r1 || strstr(r1, "\"ok\":true") == NULL || strstr(r1, "\"best_point\":") == NULL) {
        fprintf(stderr, "unexpected tune_line response: %s\n", r1 ? r1 : "NULL");
        graphula_free_string(r1);
        return 1;
    }
    graphula_free_string(r1);

    char req_desc[4096];
    snprintf(req_desc, sizeof(req_desc),
        "{\"graph\":%s,\"params\":[\"w1\",\"w2\"],\"directions_preset\":\"coordinate+diagonal\","
        "\"seed\":7,\"restarts\":2,\"output\":\"v\",\"positive\":\"yes\","
        "\"records\":%s}", graph, recs);
    char *r2 = graphula_descent_json(req_desc);
    if (!r2 || strstr(r2, "\"ok\":true") == NULL
        || strstr(r2, "\"certified\":true") == NULL
        || strstr(r2, "optimal along the searched directions") == NULL) {
        fprintf(stderr, "unexpected descent response: %s\n", r2 ? r2 : "NULL");
        graphula_free_string(r2);
        return 1;
    }
    graphula_free_string(r2);
    printf("[m9]    C ABI graphula_tune_line_json and graphula_descent_json verified\n");
    return 0;
}
EOF

cc -Wall -Wextra -Werror -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_M9/c_m9.c" -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" -o "$TMPDIR_M9/c_m9"
"$TMPDIR_M9/c_m9"

echo "[m9] PASS"
