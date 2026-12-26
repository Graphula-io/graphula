#!/bin/sh
# Milestone M8 acceptance gate:
# - M8.1: exact normalized box margin, max-margin witness dominating M5 witnesses and grids,
#         and --min-margin constraint (exits 2 when infeasible, 1 when negative).
# - M8.2: --held-out parity with graphula calibrate at the exact witness, deterministic k-fold
#         exact consensus intersection parity with separate per-fold runs, and C/Python FFI parity.
# - M8.3: deterministic zero-float corpus generator (hack/generate_brand_corpus.py) and every
#         numerical figure asserted against docs/case-study-pareto-wall.md.
set -eu
trap 'exit 130' INT TERM

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

fail() { echo "[m8] FAIL: $*" >&2; exit 1; }

TMPDIR_M8="$(mktemp -d "${TMPDIR:-/tmp}/graphula-m8.XXXXXX")"
trap 'rm -rf "$TMPDIR_M8"' EXIT

echo "[m8] 1. M8.1 & M8.2 core integration tests (all fixture pairs + 60 M6 generated 2D cases)"
"$CARGO" test -p graphula-core --test m8_margin_and_heldout -- --nocapture

echo "[m8] 2. build CLI and FFI libraries"
"$CARGO" build --quiet -p graphula-cli -p graphula-ffi
CLI_BIN="$ROOT/target/debug/graphula"

echo "[m8] 3. M8.3 deterministic corpus generator check (byte-for-byte + zero floats)"
python3 -I -B "$ROOT/hack/generate_brand_corpus.py" \
  --seed 20261206 --train 120 --held-out 80 --out-dir "$TMPDIR_M8/corpus1"
python3 -I -B "$ROOT/hack/generate_brand_corpus.py" \
  --seed 20261206 --train 120 --held-out 80 --out-dir "$TMPDIR_M8/corpus2"
cmp -s "$TMPDIR_M8/corpus1/train.jsonl" "$TMPDIR_M8/corpus2/train.jsonl" \
  || fail "generate_brand_corpus.py train.jsonl is not deterministic"
cmp -s "$TMPDIR_M8/corpus1/heldout.jsonl" "$TMPDIR_M8/corpus2/heldout.jsonl" \
  || fail "generate_brand_corpus.py heldout.jsonl is not deterministic"

echo "[m8] 4. M8.1 + M8.2 + M8.3 end-to-end CLI, calibrate parity, separate-fold consensus, FFI parity, and case-study assertions"
PYTHONDONTWRITEBYTECODE=1 python3 -I -B - "$ROOT" "$CLI_BIN" "$TMPDIR_M8" <<'PY'
import json
import os
import pathlib
import subprocess
import sys
from fractions import Fraction

root = pathlib.Path(sys.argv[1])
cli = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])

graph_path = root / "fixtures" / "brand-impersonation.json"
graph_obj = json.loads(graph_path.read_text(encoding="utf-8"))
train_path = tmp / "corpus1" / "train.jsonl"
held_path = tmp / "corpus1" / "heldout.jsonl"
case_study = (root / "docs" / "case-study-pareto-wall.md").read_text(encoding="utf-8")

# Verify zero raw floats in generated corpora
for p in (train_path, held_path):
    for line in p.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        rec = json.loads(line)
        for v in rec.get("params", {}).values():
            assert not isinstance(v, float), f"raw float in {p}: {rec}"


def run_cli(args, expect_code=0):
    proc = subprocess.run([cli] + args, capture_output=True, text=True)
    if proc.returncode != expect_code:
        raise AssertionError(
            f"expected exit {expect_code}, got {proc.returncode} for {args}\nstderr: {proc.stderr}\nstdout: {proc.stdout}"
        )
    return proc.stdout


def edge_linf_dist(u, v, p1, p2):
    u1, v1 = p1
    u2, v2 = p2
    du, dv = u2 - u1, v2 - v1
    a, b = -dv, du
    c = -(a * u1 + b * v1)
    l1 = abs(a) + abs(b)
    return max(
        Fraction(0),
        min(u1, u2) - u,
        u - max(u1, u2),
        min(v1, v2) - v,
        v - max(v1, v2),
        abs(a * u + b * v + c) / l1,
    )


def poly_margin(pt, verts, x_lo, x_hi, y_lo, y_hi):
    sx, sy = x_hi - x_lo, y_hi - y_lo
    u = (Fraction(pt["x"]) - x_lo) / sx
    v = (Fraction(pt["y"]) - y_lo) / sy
    nverts = [((Fraction(p["x"]) - x_lo) / sx, (Fraction(p["y"]) - y_lo) / sy) for p in verts]
    return min(edge_linf_dist(u, v, nverts[i], nverts[(i + 1) % len(nverts)]) for i in range(len(nverts)))


def calibrate_at_overrides(overrides, corpus_path):
    g = json.loads(json.dumps(graph_obj))
    for p in g["params"]:
        if p["name"] in overrides:
            p["default"] = overrides[p["name"]]
    g_tmp = tmp / f"graph_{abs(hash(tuple(sorted(overrides.items()))))}.json"
    g_tmp.write_text(json.dumps(g), encoding="utf-8")
    cal = json.loads(run_cli([
        "calibrate", str(g_tmp), "--input", str(corpus_path),
        "--output", "verdict", "--positive", "impersonation", "--json",
    ]))
    return cal["primary"]


def assert_held_out_matches_calibrate(held_out, cal_primary):
    b = cal_primary["binary"]
    assert held_out["labeled_records"] == cal_primary["labeled_records"]
    assert held_out["determined_records"] == cal_primary["determined_records"]
    assert held_out["unresolved"] == cal_primary["unresolved_records"]
    assert held_out["outside_scope"] == cal_primary["outside_scope_records"]
    assert held_out["tp"] == b["tp"]
    assert held_out["fp"] == b["fp"]
    assert held_out["tn"] == b["tn"]
    assert held_out["fn"] == b["fn"]
    for k in ("precision", "recall", "fpr", "fnr", "f1"):
        assert held_out[k] == b[k], (k, held_out[k], b[k])


# --- 1. Case study Step 1: baseline train & held-out calibrate ---
cal_train = json.loads(run_cli([
    "calibrate", str(graph_path), "--input", str(train_path),
    "--output", "verdict", "--positive", "impersonation", "--json",
]))["primary"]
cal_held = json.loads(run_cli([
    "calibrate", str(graph_path), "--input", str(held_path),
    "--output", "verdict", "--positive", "impersonation", "--json",
]))["primary"]

assert (cal_train["labeled_records"], cal_train["determined_records"],
        cal_train["unresolved_records"], cal_train["outside_scope_records"]) == (120, 114, 3, 3)
bt = cal_train["binary"]
assert (bt["tp"], bt["fp"], bt["tn"], bt["fn"]) == (43, 19, 45, 7)
assert (Fraction(bt["precision"]), Fraction(bt["recall"]), Fraction(bt["fpr"]), Fraction(bt["f1"])) == (
    Fraction(43, 62), Fraction(43, 50), Fraction(19, 64), Fraction(43, 56)
)

assert (cal_held["labeled_records"], cal_held["determined_records"],
        cal_held["unresolved_records"], cal_held["outside_scope_records"]) == (80, 76, 2, 2)
bh = cal_held["binary"]
assert (bh["tp"], bh["fp"], bh["tn"], bh["fn"]) == (30, 12, 32, 2)
assert (Fraction(bh["precision"]), Fraction(bh["recall"]), Fraction(bh["fpr"]), Fraction(bh["f1"])) == (
    Fraction(5, 7), Fraction(15, 16), Fraction(3, 11), Fraction(30, 37)
)

# --- 2. Case study Step 2: 1D threshold Pareto frontier + empty 5-fold consensus + infeasible min-margin ---
t_thr = json.loads(run_cli([
    "tune", str(graph_path), "--input", str(train_path),
    "--held-out", str(held_path), "--folds", "5",
    "--param", "impersonation_threshold", "--output", "verdict", "--positive", "impersonation",
    "--objective", "recall", "--max-fpr", "0", "--json",
]))
assert len(t_thr["intervals"]) == 82
b = t_thr["best"]
assert b["interval"] == "(69.675, 70.725]" and (Fraction(b["lo"]), b["lo_inc"], Fraction(b["hi"]), b["hi_inc"]) == (
    Fraction("69.675"), False, Fraction("70.725"), True
)
assert Fraction(b["width"]) == Fraction("1.05")
assert Fraction(b["margin"]) == Fraction("0.007")
assert Fraction(b["witness"]) == Fraction("70.2")
assert (b["tp"], b["fp"], b["tn"], b["fn"]) == (24, 0, 64, 26)
assert (Fraction(b["recall"]), Fraction(b["f1"])) == (Fraction(12, 25), Fraction(24, 37))
assert b["left_flip_ids"] == ["train-099"] and b["right_flip_ids"] == ["train-033"]

ho = t_thr["held_out"]
assert (ho["tp"], ho["fp"], ho["tn"], ho["fn"], ho["unresolved"], ho["outside_scope"]) == (17, 0, 44, 15, 2, 2)
assert (Fraction(ho["recall"]), Fraction(ho["f1"]), Fraction(ho["accuracy"])) == (
    Fraction(17, 32), Fraction(34, 49), Fraction(61, 76)
)
assert_held_out_matches_calibrate(ho, calibrate_at_overrides({"impersonation_threshold": b["witness"]}, held_path))

kf = t_thr["kfold"]
assert kf["k"] == 5 and kf["evaluated_folds"] == 5
agg = kf["aggregate_val"]
assert (agg["tp"], agg["fp"], agg["tn"], agg["fn"]) == (23, 1, 63, 27)
assert (Fraction(agg["precision"]), Fraction(agg["recall"]), Fraction(agg["fpr"]), Fraction(agg["f1"])) == (
    Fraction(23, 24), Fraction(23, 50), Fraction(1, 64), Fraction(23, 37)
)
assert kf["consensus"]["empty"] is True and kf["consensus"]["intervals"] == []

# --min-margin 1/100 filters out the 0.70% interval and drops recall to 44%
t_thr_m1 = json.loads(run_cli([
    "tune", str(graph_path), "--input", str(train_path),
    "--param", "impersonation_threshold", "--output", "verdict", "--positive", "impersonation",
    "--objective", "recall", "--max-fpr", "0", "--min-margin", "1/100", "--json",
], expect_code=0))
assert Fraction(t_thr_m1["best"]["margin"]) == Fraction(53, 3000)
assert Fraction(t_thr_m1["best"]["recall"]) == Fraction(11, 25)
assert (t_thr_m1["best"]["tp"], t_thr_m1["best"]["fn"]) == (22, 28)

# Infeasible --min-margin 1/10 exits 2 and returns best=null
t_thr_inf = json.loads(run_cli([
    "tune", str(graph_path), "--input", str(train_path),
    "--param", "impersonation_threshold", "--output", "verdict", "--positive", "impersonation",
    "--objective", "recall", "--max-fpr", "0", "--min-margin", "1/10", "--json",
], expect_code=2))
assert t_thr_inf["best"] is None

# Negative --min-margin and invalid --folds fail closed (exit 1) on both tune and tune2d
for bad_args in (
    ["tune", str(graph_path), "--input", str(train_path), "--param", "impersonation_threshold",
     "--output", "verdict", "--positive", "impersonation", "--min-margin", "-1/100", "--json"],
    ["tune2d", str(graph_path), "--input", str(train_path), "--param-x", "impersonation_threshold",
     "--param-y", "visual_weight", "--output", "verdict", "--positive", "impersonation", "--min-margin", "-1/100", "--json"],
    ["tune", str(graph_path), "--input", str(train_path), "--param", "impersonation_threshold",
     "--output", "verdict", "--positive", "impersonation", "--folds", "1", "--json"],
    ["tune2d", str(graph_path), "--input", str(train_path), "--param-x", "impersonation_threshold",
     "--param-y", "visual_weight", "--output", "verdict", "--positive", "impersonation", "--folds", "999", "--json"],
):
    run_cli(bad_args, expect_code=1)

# Multi-cell merged region CLI check on fixture (login_form_score x domain_age_days has pieces > 1)
multi = json.loads(run_cli([
    "tune2d", str(graph_path), "--input", str(root / "fixtures" / "brand-impersonation-labeled.jsonl"),
    "--param-x", "login_form_score", "--param-y", "domain_age_days",
    "--output", "verdict", "--positive", "impersonation", "--json",
]))
assert multi["best_region"]["pieces"] > 1 and Fraction(multi["best_region"]["margin"]) > 0

# --- 3. Case study Step 3: 1D visual_weight breakthrough + 5-fold exact consensus ---
t_vw = json.loads(run_cli([
    "tune", str(graph_path), "--input", str(train_path),
    "--held-out", str(held_path), "--folds", "5",
    "--param", "visual_weight", "--output", "verdict", "--positive", "impersonation",
    "--objective", "f1", "--json",
]))
assert len(t_vw["intervals"]) == 40
bw = t_vw["best"]
assert (Fraction(bw["lo"]), bw["lo_inc"], Fraction(bw["hi"]), bw["hi_inc"]) == (Fraction(59500, 803), False, Fraction(100), True)
assert Fraction(bw["width"]) == Fraction(20800, 803)
assert Fraction(bw["margin"]) == Fraction(104, 803)
assert Fraction(bw["witness"]) == Fraction(69900, 803)
assert (bw["tp"], bw["fp"], bw["tn"], bw["fn"]) == (50, 0, 64, 0)
assert (bw["precision"], bw["recall"], bw["fpr"], bw["f1"]) == ("1", "1", "0", "1")
assert bw["left_flip_ids"] == ["train-099"] and bw["right_flip_ids"] == []

how = t_vw["held_out"]
assert (how["tp"], how["fp"], how["tn"], how["fn"], how["unresolved"], how["outside_scope"]) == (32, 0, 44, 0, 2, 2)
assert (how["precision"], how["recall"], how["fpr"], how["f1"]) == ("1", "1", "0", "1")
assert_held_out_matches_calibrate(how, calibrate_at_overrides({"visual_weight": bw["witness"]}, held_path))

kfw = t_vw["kfold"]
assert kfw["k"] == 5 and kfw["evaluated_folds"] == 5
assert (kfw["aggregate_val"]["tp"], kfw["aggregate_val"]["fp"],
        kfw["aggregate_val"]["tn"], kfw["aggregate_val"]["fn"]) == (50, 0, 64, 0)
cw = kfw["consensus"]
assert cw["empty"] is False and len(cw["intervals"]) == 1
assert Fraction(cw["total_width"]) == Fraction(20800, 803)
assert Fraction(cw["witness"]) == Fraction(69900, 803)
assert Fraction(cw["margin"]) == Fraction(104, 803)

# Independently verify 1D 5-fold consensus by running 5 separate CLI tune invocations!
train_lines = [l for l in train_path.read_text(encoding="utf-8").splitlines() if l.strip()]


def intersect_iv(a, b):
    lo_a, lo_inc_a, hi_a, hi_inc_a = a
    lo_b, lo_inc_b, hi_b, hi_inc_b = b
    if lo_a > lo_b:
        lo, lo_inc = lo_a, lo_inc_a
    elif lo_b > lo_a:
        lo, lo_inc = lo_b, lo_inc_b
    else:
        lo, lo_inc = lo_a, lo_inc_a and lo_inc_b
    if hi_a < hi_b:
        hi, hi_inc = hi_a, hi_inc_a
    elif hi_b < hi_a:
        hi, hi_inc = hi_b, hi_inc_b
    else:
        hi, hi_inc = hi_a, hi_inc_a and hi_inc_b
    if lo < hi or (lo == hi and lo_inc and hi_inc):
        return (lo, lo_inc, hi, hi_inc)
    return None


sep_1d_sets = []
for f in range(5):
    f_train = tmp / f"fold1d_{f}.jsonl"
    f_train.write_text("\n".join(l for idx, l in enumerate(train_lines) if idx % 5 != f) + "\n", encoding="utf-8")
    f_doc = json.loads(run_cli([
        "tune", str(graph_path), "--input", str(f_train),
        "--param", "visual_weight", "--output", "verdict", "--positive", "impersonation",
        "--objective", "f1", "--json",
    ]))
    best_f1 = Fraction(f_doc["best"]["f1"])
    opt = [
        (Fraction(iv["lo"]), iv["lo_inc"], Fraction(iv["hi"]), iv["hi_inc"])
        for iv in f_doc["intervals"]
        if iv["feasible"] and iv["f1"] is not None and Fraction(iv["f1"]) == best_f1
    ]
    sep_1d_sets.append(opt)

acc_1d = sep_1d_sets[0]
for nxt in sep_1d_sets[1:]:
    acc_1d = [iv for a in acc_1d for b_iv in nxt if (iv := intersect_iv(a, b_iv)) is not None]
got_1d = [(Fraction(iv["lo"]), iv["lo_inclusive"], Fraction(iv["hi"]), iv["hi_inclusive"]) for iv in cw["intervals"]]
assert got_1d == acc_1d, (got_1d, acc_1d)

# --- 4. Case study Step 4: 2D joint tune + M5 vs M8 margin + held-out calibrate parity + separate-fold 2D consensus ---
t2 = json.loads(run_cli([
    "tune2d", str(graph_path), "--input", str(train_path),
    "--held-out", str(held_path), "--folds", "5",
    "--param-x", "impersonation_threshold", "--param-y", "visual_weight",
    "--output", "verdict", "--positive", "impersonation",
    "--objective", "f1", "--json",
]))
assert t2["evaluated_records"] == 120
assert t2["separating_lines_count"] == 84
assert t2["cells_count"] == 1458
assert t2["regions_count"] == 1458
assert t2["counters"]["dual_edges"] == 2825
assert t2["counters"]["owner_updates"] == 2868
assert t2["counters"]["point_evaluations"] == 0
assert t2["counters"]["peak_active_cells"] == 82

reg = t2["best_region"]
cell = t2["best"]
assert reg["index"] == 132 and cell["index"] == 132
assert Fraction(reg["area"]) == Fraction(56527, 208)
assert Fraction(reg["area_fraction"]) == Fraction(56527, 1560000)
assert reg["witness"] == {"x": "3171057/52880", "y": "123375/1322"}
assert Fraction(reg["margin"]) == Fraction(353, 5288)
assert cell["witness"] == {"x": "2925717/52000", "y": "26419/286"}

m5_m = poly_margin(cell["witness"], cell["vertices"], Fraction(20), Fraction(95), Fraction(0), Fraction(100))
m8_m = poly_margin(reg["witness"], cell["vertices"], Fraction(20), Fraction(95), Fraction(0), Fraction(100))
assert m5_m == Fraction(1801, 57575)
assert m8_m == Fraction(353, 5288)
assert m8_m > 2 * m5_m

border_ids = sorted(c["id"] for b_edge in reg["boundaries"] for c in b_edge["changes"])
assert border_ids == ["train-026", "train-032", "train-099", "train-116"], border_ids

ho2 = t2["held_out"]
assert (ho2["tp"], ho2["fp"], ho2["tn"], ho2["fn"], ho2["unresolved"], ho2["outside_scope"]) == (32, 0, 44, 0, 2, 2)
assert_held_out_matches_calibrate(
    ho2,
    calibrate_at_overrides(
        {"impersonation_threshold": reg["witness"]["x"], "visual_weight": reg["witness"]["y"]},
        held_path,
    ),
)

kf2 = t2["kfold"]
assert kf2["k"] == 5 and kf2["evaluated_folds"] == 5
assert (kf2["aggregate_val"]["tp"], kf2["aggregate_val"]["fp"],
        kf2["aggregate_val"]["tn"], kf2["aggregate_val"]["fn"]) == (50, 0, 64, 0)
c2 = kf2["consensus"]
assert c2["empty"] is False and c2["cells_count"] == 1
assert Fraction(c2["area_fraction"]) == Fraction(56527, 1560000)
assert c2["witness"] == {"x": "3171057/52880", "y": "123375/1322"}
assert Fraction(c2["margin"]) == Fraction(353, 5288)

# Independently verify 2D 5-fold consensus by exact Sutherland-Hodgman intersection of separate runs!
def clip_poly_halfplane(poly, p1, p2):
    # Keep points to the left/on directed edge p1 -> p2
    x1, y1 = p1
    x2, y2 = p2
    dx, dy = x2 - x1, y2 - y1
    def side(pt):
        return dx * (pt[1] - y1) - dy * (pt[0] - x1)
    out = []
    n = len(poly)
    for i in range(n):
        a = poly[i]
        b = poly[(i + 1) % n]
        sa, sb = side(a), side(b)
        if sa >= 0:
            out.append(a)
        if (sa >= 0) != (sb >= 0):
            t = sa / (sa - sb)
            out.append((a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])))
    # Deduplicate consecutive equal vertices
    dedup = []
    for pt in out:
        if not dedup or dedup[-1] != pt:
            dedup.append(pt)
    if len(dedup) > 1 and dedup[0] == dedup[-1]:
        dedup.pop()
    return dedup if len(dedup) >= 3 else []


def poly_area(poly):
    s = Fraction(0)
    n = len(poly)
    for i in range(n):
        x1, y1 = poly[i]
        x2, y2 = poly[(i + 1) % n]
        s += x1 * y2 - x2 * y1
    return abs(s) / 2


def poly_intersect(a, b):
    cur = list(a)
    nb = len(b)
    for i in range(nb):
        cur = clip_poly_halfplane(cur, b[i], b[(i + 1) % nb])
        if not cur:
            return None
    return cur if poly_area(cur) > 0 else None


sep_2d_sets = []
for f in range(5):
    f_train = tmp / f"fold2d_{f}.jsonl"
    f_train.write_text("\n".join(l for idx, l in enumerate(train_lines) if idx % 5 != f) + "\n", encoding="utf-8")
    f_doc = json.loads(run_cli([
        "tune2d", str(graph_path), "--input", str(f_train),
        "--param-x", "impersonation_threshold", "--param-y", "visual_weight",
        "--output", "verdict", "--positive", "impersonation",
        "--objective", "f1", "--json",
    ]))
    best_f1 = Fraction(f_doc["best_region"]["largest_cell"]["f1"])
    opt_polys = []
    for r in f_doc["regions"]:
        lc = r["largest_cell"]
        if r["feasible"] and lc["f1"] is not None and Fraction(lc["f1"]) == best_f1:
            for cidx in r["cells"]:
                verts = [(Fraction(v["x"]), Fraction(v["y"])) for v in f_doc["cells"][cidx]["vertices"]]
                opt_polys.append(verts)
    sep_2d_sets.append(opt_polys)

acc_2d = sep_2d_sets[0]
for nxt in sep_2d_sets[1:]:
    acc_2d = [p for a in acc_2d for b_p in nxt if (p := poly_intersect(a, b_p)) is not None]
sep_area = sum(poly_area(p) for p in acc_2d)
assert len(acc_2d) == c2["cells_count"] == 1
assert sep_area == Fraction(c2["total_area"])

# 2D --min-margin feasible (1/20) vs infeasible (--max-fpr 0 --min-margin 1/10 and --min-margin 1/5 -> exit 2)
t2_ok = json.loads(run_cli([
    "tune2d", str(graph_path), "--input", str(train_path),
    "--param-x", "impersonation_threshold", "--param-y", "visual_weight",
    "--output", "verdict", "--positive", "impersonation",
    "--objective", "f1", "--min-margin", "1/20", "--json",
], expect_code=0))
assert t2_ok["best_region"]["index"] == 132

t2_inf_fpr = json.loads(run_cli([
    "tune2d", str(graph_path), "--input", str(train_path),
    "--param-x", "impersonation_threshold", "--param-y", "visual_weight",
    "--output", "verdict", "--positive", "impersonation",
    "--objective", "f1", "--max-fpr", "0", "--min-margin", "1/10", "--json",
], expect_code=2))
assert t2_inf_fpr["best"] is None and t2_inf_fpr["best_region"] is None

t2_inf = json.loads(run_cli([
    "tune2d", str(graph_path), "--input", str(train_path),
    "--param-x", "impersonation_threshold", "--param-y", "visual_weight",
    "--output", "verdict", "--positive", "impersonation",
    "--objective", "f1", "--min-margin", "1/5", "--json",
], expect_code=2))
assert t2_inf["best"] is None and t2_inf["best_region"] is None

# --- 5. Verify every literal figure in docs/case-study-pareto-wall.md matches the run above ---
expected_tokens = [
    "20261206", "120", "80", "114", "76",
    "43 / 19 / 45 / 7", "69.35% (43/62)", "86.00% (0.86)", "29.69% (0.296875)", "76.79% (43/56)",
    "30 / 12 / 32 / 2", "71.43% (5/7)", "93.75% (0.9375)", "27.27% (3/11)", "81.08% (30/37)",
    "82 exact constant-confusion intervals", "(69.675, 70.725]", "1.05", "0.70% (0.007)", "70.2",
    "48.00% (0.48)", "64.86% (24/37)", "53.13% (0.53125)", "69.39% (34/49)", "80.26% (61/76)",
    "95.83% (23/24)", "46.00% (0.46)", "1.56% (0.015625)", "62.16% (23/37)", "68.4125",
    "40 exact constant-confusion intervals", "(59500/803, 100]", "20800/803", "12.95% (104/803)", "69900/803",
    "84` separating lines", "1458` exact convex polygons", "2825", "2868", "82",
    "#R132", "56527/208", "56527/1560000", "2925717/52000", "26419/286", "1801/57575",
    "3171057/52880", "123375/1322", "353/5288", "train-032", "train-026", "train-099", "train-116",
]
for tok in expected_tokens:
    assert tok in case_study, f"case study missing verified figure/token: {tok!r}"

# --- 6. C/Python FFI parity for M8 tune & tune2d + strict float/bool rejection ---
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")

train_jsonl = train_path.read_text(encoding="utf-8")
held_jsonl = held_path.read_text(encoding="utf-8")

ffi_1d = ffi.tune(
    graph_obj, "visual_weight", "verdict", "impersonation",
    jsonl=train_jsonl, min_margin="1/10", held_out_jsonl=held_jsonl, folds=5,
)
assert ffi_1d["ok"] is True
assert ffi_1d["best"]["margin"] == bw["margin"]
assert ffi_1d["held_out"] == t_vw["held_out"]
assert ffi_1d["kfold"] == t_vw["kfold"]

ffi_2d = ffi.tune2d(
    graph_obj, "impersonation_threshold", "visual_weight", "verdict", "impersonation",
    jsonl=train_jsonl, min_margin="1/20", held_out_jsonl=held_jsonl, folds=5,
)
assert ffi_2d["ok"] is True
assert ffi_2d["best_region"] == t2["best_region"]
assert ffi_2d["held_out"] == t2["held_out"]
assert ffi_2d["kfold"] == t2["kfold"]

# Python binding must reject float min_margin and bool folds
for bad_call in (
    lambda: ffi.tune(graph_obj, "visual_weight", "verdict", "impersonation", jsonl=train_jsonl, min_margin=0.05),
    lambda: ffi.tune2d(graph_obj, "impersonation_threshold", "visual_weight", "verdict", "impersonation", jsonl=train_jsonl, folds=True),
):
    try:
        bad_call()
    except TypeError:
        pass
    else:
        raise AssertionError("expected TypeError for float min_margin or bool folds")

print("[m8]    verified M8.1 max-margin witness (353/5288 vs M5 1801/57575), --min-margin exit 2,")
print("[m8]    M8.2 held-out calibrate parity + independent 5-fold 1D/2D consensus intersection + FFI parity,")
print(f"[m8]    and M8.3 deterministic generator + all {len(expected_tokens)} figures in docs/case-study-pareto-wall.md")
PY

echo "[m8] PASS"
