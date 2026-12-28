#!/bin/sh
# M7 acceptance: 2D tuning over the dual graph of the arrangement
# (docs/design/m7-arrangement-dual-graph-tuning.md).
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

# The gate fixes its own seeds and case counts. A caller's settings must not change what it runs.
unset GRAPHULA_CHECK_SEED GRAPHULA_CHECK_CASES

TMPDIR_M7="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M7"' EXIT
# Some shells run the EXIT trap on a signal and some do not. Exiting from the signal runs it.
trap 'exit 130' INT TERM

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

echo "[m7] 1. the sweep, the walk and the counting of M5 agree, and the regions hold against recomputed classes"
PATHS="$TMPDIR_M7/paths.log"
if ! "$CARGO" test -p graphula-core --test tune2d_paths -- --nocapture >"$PATHS" 2>&1; then
  cat "$PATHS" >&2
  fail "cargo test -p graphula-core --test tune2d_paths"
fi
# Not anchored at the start of a line: the test harness can print "test <name> ... " first.
PYTHONDONTWRITEBYTECODE=1 python3 -I -B - "$PATHS" <<'PY'
import re, sys

text = open(sys.argv[1], encoding="utf-8").read()
# Each family of cases prints one line of totals. The regions of every family are checked
# against classes the test recomputes, and three families must hold regions of several cells.
families = {
    "fixture corpus": True,
    "generated corpora": True,
    "dense arrangements": False,
    "wedge arrangements": True,
}
for family, several in families.items():
    m = re.search(
        rf"tune2d_paths: {family}: (\d+) cases: .*?(\d+) compared with the walk; (\d+) cells, .*?"
        r"(\d+) regions checked against recomputed classes, in (\d+) cases with every cell recomputed, "
        r"(\d+) cases with a region of several cells and at most (\d+) cells in one region; "
        r"(\d+) shared edges inside a region and (\d+) between two regions; "
        r"(\d+) boundaries compared with the classes",
        text,
    )
    assert m, f"no totals for the {family}"
    cases, walked, cells, regions, recomputed, with_several, most, phantom, real, boundaries = map(int, m.groups())
    assert walked > 0 and recomputed == walked, (family, walked, recomputed)
    assert 0 < regions <= cells and boundaries > 0, (family, regions, cells, boundaries)
    if several:
        assert with_several > 0 and most > 1 and phantom > 0 and regions < cells, (family, with_several, most, phantom)
    print(
        f"[m7]    {family}: {cells} cells in {regions} regions over {walked} cases; "
        f"{phantom} shared edges inside a region, {real} between two; {boundaries} boundaries compared; "
        f"at most {most} cells in one region"
    )
m = re.search(
    r"tune2d_paths: fine arrangements: (\d+) cases: in (\d+) the balanced sum of M5 leaves i128 .*?"
    r"in (\d+) the sum of tune_2d itself went on in wide integers",
    text,
)
assert m and int(m.group(2)) > 0 and int(m.group(3)) > 0, "no case in which a sum of cell areas leaves i128"
print(f"[m7]    fine arrangements: {m.group(1)} cases, the sum of M5 leaves i128 in {m.group(2)}, tune_2d summed in wide integers in {m.group(3)}")
PY

echo "[m7] 2. the regions of the labeled fixture, read from the CLI and checked with exact fractions"
"$CARGO" build -p graphula-cli -p graphula-ffi --quiet
BIN="$ROOT/target/debug/graphula"
PYTHONDONTWRITEBYTECODE=1 python3 -I -B - "$ROOT" "$BIN" "$TMPDIR_M7" <<'PY'
from fractions import Fraction
import itertools
import json
import os
import pathlib
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
cli_bin = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")

graph_path = root / "fixtures" / "brand-impersonation.json"
jsonl_path = root / "fixtures" / "brand-impersonation-labeled.jsonl"
graph = json.loads(graph_path.read_text(encoding="utf-8"))
records = [json.loads(line) for line in jsonl_path.read_text(encoding="utf-8").splitlines() if line.strip()]
OUTPUT, POSITIVE = "verdict", "impersonation"
labeled = [r for r in records if OUTPUT in r.get("expected", {})]
bounded = [p["name"] for p in graph["params"] if "min" in p and "max" in p]


def class_at(record, axis_x, axis_y, point):
    """The class of one record at a point, from the C interface's point evaluation."""
    params = dict(record.get("params", {}))
    params[axis_x], params[axis_y] = point["x"], point["y"]
    res = ffi.eval_point(graph, circumstances=record.get("circumstances"), params=params, outputs=[OUTPUT])
    assert res["ok"] is True, res
    out = res["outputs"][OUTPUT]
    if out["status"] == "unresolved":
        return "unresolved"
    if out["status"] == "outsideScope":
        return "outside_scope"
    if out["type"] == "sym":
        return "positive" if out["sym"] == POSITIVE else "negative"
    return "positive" if POSITIVE in out["tags"] else "negative"


def counts(classes):
    t = {"tp": 0, "fp": 0, "tn": 0, "fn": 0, "unresolved": 0, "outside_scope": 0}
    for record, cls in zip(labeled, classes):
        truth = record["expected"][OUTPUT] == POSITIVE
        if cls == "unresolved" or cls == "outside_scope":
            t[cls] += 1
        elif cls == "positive":
            t["tp" if truth else "fp"] += 1
        else:
            t["fn" if truth else "tn"] += 1
    return t


totals = {"runs": 0, "refused": 0, "cells": 0, "regions": 0, "several": 0, "boundaries": 0, "phantom": 0, "most": 0, "cells_evaluated": 0}
for axis_x, axis_y in itertools.combinations(bounded, 2):
    run = subprocess.run(
        [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", axis_x, "--param-y", axis_y,
         "--output", OUTPUT, "--positive", POSITIVE, "--json"],
        capture_output=True, text=True,
    )
    if run.returncode != 0:
        # A pair whose product is not affine is refused. It is counted and not checked.
        assert "affine" in run.stderr.lower(), (axis_x, axis_y, run.stderr)
        totals["refused"] += 1
        continue
    doc = json.loads(run.stdout)
    where = f"{axis_x} x {axis_y}"
    assert doc["cells_listed"] is True, where
    cells, regions = doc["cells"], doc["regions"]
    assert doc["regions_count"] == len(regions) == doc["counters"]["regions"], where

    # Every cell is in exactly one region, and a region has as many cells as it says.
    region_of = {}
    for region in regions:
        assert region["pieces"] == len(region["cells"]) >= 1, where
        for c in region["cells"]:
            assert c not in region_of, (where, c)
            region_of[c] = region["index"]
    assert sorted(region_of) == list(range(len(cells))), where

    # Areas, exactly: a region is the sum of its cells, and the regions sum to the box.
    box = Fraction(doc["total_area"])
    assert sum(Fraction(r["area"]) for r in regions) == box, where
    for region in regions:
        assert Fraction(region["area"]) == sum(Fraction(cells[c]["area"]) for c in region["cells"]), where
        assert Fraction(region["area_fraction"]) * box == Fraction(region["area"]), where

    # Every record has one class at the witness of every cell of a region, and the counts of every
    # cell are those of that class. The largest cell is the one of greatest area, the least
    # witness among equals.
    classes = {}
    for region in regions:
        of_region = None
        for c in region["cells"]:
            cell = cells[c]
            here = [class_at(r, axis_x, axis_y, cell["witness"]) for r in labeled]
            if of_region is None:
                of_region = here
            assert here == of_region, (where, region["index"], c)
            expected = counts(here)
            got = {k: cell[k] for k in expected}
            assert got == expected, (where, region["index"], c, got, expected)
            totals["cells_evaluated"] += 1
        classes[region["index"]] = of_region
        witness = lambda c: (Fraction(cells[c]["witness"]["x"]), Fraction(cells[c]["witness"]["y"]))
        largest = min(region["cells"], key=lambda c: (-Fraction(cells[c]["area"]), witness(c)))
        assert region["largest_cell"] == cells[largest], (where, region["index"], largest)

    # Cells that share an edge, from their vertices alone.
    by_ends = {}
    for cell in cells:
        v = [(p["x"], p["y"]) for p in cell["vertices"]]
        for k in range(len(v)):
            a, b = v[k], v[(k + 1) % len(v)]
            by_ends.setdefault(frozenset((a, b)), []).append(cell["index"])
    neighbors = set()
    for pair in by_ends.values():
        if len(pair) == 2 and region_of[pair[0]] != region_of[pair[1]]:
            neighbors.add((region_of[pair[0]], region_of[pair[1]]))
            neighbors.add((region_of[pair[1]], region_of[pair[0]]))
        elif len(pair) == 2:
            totals["phantom"] += 1

    # Two regions that share an edge differ in the class of at least one record, and the boundary
    # carries the exact differing count plus the first K records (or all when unbounded).
    listed = set()
    border_cap = doc["max_border_records"]
    for region in regions:
        here = classes[region["index"]]
        for boundary in region["boundaries"]:
            there = classes[boundary["neighbor"]]
            differing = [
                {"id": r["id"], "from": a, "to": b}
                for r, a, b in zip(labeled, here, there)
                if a != b
            ]
            expected_changes = differing if border_cap is None else differing[:border_cap]
            assert differing and boundary["changes_count"] == len(differing), (where, region["index"], boundary["neighbor"])
            assert boundary["changes"] == expected_changes, (where, region["index"], boundary["neighbor"])
            listed.add((region["index"], boundary["neighbor"]))
            totals["boundaries"] += 1
    assert listed == neighbors, (where, sorted(listed ^ neighbors)[:4])

    # The cell reported as best is the largest cell of the best region.
    if doc["best_region"] is not None:
        assert doc["best_region"] == regions[doc["best_region"]["index"]], where
        assert doc["best"] == doc["best_region"]["largest_cell"], where

    totals["runs"] += 1
    totals["cells"] += len(cells)
    totals["regions"] += len(regions)
    totals["several"] += any(r["pieces"] > 1 for r in regions)
    totals["most"] = max(totals["most"], max(r["pieces"] for r in regions))

assert totals["runs"] >= 20 and totals["several"] >= 10 and totals["phantom"] > 0 and totals["regions"] < totals["cells"], totals
assert totals["cells_evaluated"] == totals["cells"], totals
print(
    f"[m7]    {totals['runs']} pairs of parameters checked, {totals['refused']} refused as not affine: "
    f"{totals['cells']} cells in {totals['regions']} regions, every cell evaluated for every record, "
    f"{totals['several']} pairs with a region of several cells, "
    f"at most {totals['most']} cells in one region, {totals['phantom']} shared edges inside a region, "
    f"{totals['boundaries']} boundaries equal to the records whose class differs"
)

# One pair is kept for the next step: its optimal plateau is one region of several cells.
doc = json.loads(subprocess.run(
    [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", "login_form_score",
     "--param-y", "domain_age_days", "--output", OUTPUT, "--positive", POSITIVE, "--json",
     "--html", str(tmp / "regions.html")],
    capture_output=True, text=True, check=True,
).stdout)
(tmp / "regions.json").write_text(json.dumps(doc), encoding="utf-8")
best = doc["best_region"]
assert best["pieces"] > 1 and doc["optimal_regions_count"] == 1 and doc["optimal_cells_count"] == best["pieces"], best["pieces"]
assert Fraction(doc["optimal_area_fraction"]) == Fraction(best["area_fraction"])

def check_text(doc, axis_x, axis_y, extra):
    """The text report of a run says what its JSON says."""
    text = subprocess.run(
        [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", axis_x,
         "--param-y", axis_y, "--output", OUTPUT, "--positive", POSITIVE] + extra,
        capture_output=True, text=True, check=True,
    ).stdout
    counters, region = doc["counters"], doc["best_region"]
    assert f"Regions: {doc['regions_count']} (" in text, text
    assert f"shared edges that separate nothing: {counters['phantom_edges']} of {counters['dual_edges']})" in text, text
    assert f"Region #R{region['index']}: " in text and f" in {region['pieces']} polygons, " in text, text
    assert f"regions at the optimum: {doc['optimal_regions_count']}" in text, text
    borders = [line.strip() for line in text.splitlines() if line.strip().startswith("borders #R")]
    assert len(borders) == len(region["boundaries"]) > 0, (len(borders), len(region["boundaries"]))
    for line, boundary in zip(borders, region["boundaries"]):
        changes = boundary["changes"]
        n = boundary["changes_count"]
        said = "1 record changes class" if n == 1 else f"{n} records change class"
        # A border prints its first four records (or fewer if capped below 4) and says how many more there are.
        shown_items = changes[:4]
        shown = ", ".join(f"{c['id']} {c['from']}->{c['to']}" for c in shown_items)
        more = f", and {n - len(shown_items)} more" if n > len(shown_items) else ""
        assert line == f"borders #R{boundary['neighbor']}: {said} ({shown}{more})", (line, boundary)
    return max(b["changes_count"] for b in region["boundaries"])


check_text(doc, "login_form_score", "domain_age_days", [])
# The sweep held fewer open sets of cells than its line crossed cells: the two counters differ.
counters = doc["counters"]
assert 1 <= counters["peak_open_regions"] < counters["peak_active_cells"], counters

# A second pair, whose plateau is larger than its best region and one of whose borders changes
# more records than a line prints, for the text report here and the heatmap of the next step.
other = json.loads(subprocess.run(
    [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", "lexical_similarity",
     "--param-y", "domain_age_days", "--output", OUTPUT, "--positive", POSITIVE, "--objective", "precision",
     "--json", "--html", str(tmp / "plateau.html")],
    capture_output=True, text=True, check=True,
).stdout)
(tmp / "plateau.json").write_text(json.dumps(other), encoding="utf-8")
assert 1 < other["best_region"]["pieces"] < other["optimal_cells_count"], (other["best_region"]["pieces"], other["optimal_cells_count"])
assert check_text(other, "lexical_similarity", "domain_age_days", ["--objective", "precision"]) > 4

# M12 §3.5: bounded border witness lists (--max-border-records / --all-border-records) preserve exact counts.
capped = json.loads(subprocess.run(
    [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", "lexical_similarity",
     "--param-y", "domain_age_days", "--output", OUTPUT, "--positive", POSITIVE, "--objective", "precision",
     "--max-border-records", "2", "--json"],
    capture_output=True, text=True, check=True,
).stdout)
assert capped["max_border_records"] == 2
assert check_text(capped, "lexical_similarity", "domain_age_days", ["--objective", "precision", "--max-border-records", "2"]) > 4
for b_cap, b_full in zip(capped["best_region"]["boundaries"], other["best_region"]["boundaries"]):
    assert b_cap["changes_count"] == b_full["changes_count"]
    assert b_cap["changes"] == b_full["changes"][:2]
unbounded = json.loads(subprocess.run(
    [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", "lexical_similarity",
     "--param-y", "domain_age_days", "--output", OUTPUT, "--positive", POSITIVE, "--objective", "precision",
     "--all-border-records", "--json"],
    capture_output=True, text=True, check=True,
).stdout)
assert unbounded["max_border_records"] is None
for b_all in unbounded["best_region"]["boundaries"]:
    assert len(b_all["changes"]) == b_all["changes_count"]
conflict = subprocess.run(
    [cli_bin, "tune2d", str(graph_path), "--input", str(jsonl_path), "--param-x", "lexical_similarity",
     "--param-y", "domain_age_days", "--output", OUTPUT, "--positive", POSITIVE,
     "--max-border-records", "2", "--all-border-records", "--json"],
    capture_output=True, text=True,
)
assert conflict.returncode != 0, "mutually exclusive border flags must fail closed"
PY

echo "[m7] 3. the C interface, the Python binding and the HTML export give the regions the CLI prints"
PYTHONDONTWRITEBYTECODE=1 python3 -I -B - "$ROOT" "$TMPDIR_M7" <<'PY'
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
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")
graph = json.loads((root / "fixtures" / "brand-impersonation.json").read_text(encoding="utf-8"))
jsonl = (root / "fixtures" / "brand-impersonation-labeled.jsonl").read_text(encoding="utf-8")
cli_doc = json.loads((tmp / "regions.json").read_text(encoding="utf-8"))

res = ffi.tune2d(graph, "login_form_score", "domain_age_days", "verdict", "impersonation", jsonl=jsonl)
assert res["ok"] is True, res
for key in ("counters", "cells", "best", "pareto_frontier", "regions_count", "optimal_regions_count", "best_region", "regions"):
    assert res[key] == cli_doc[key], key

SOLID = 'stroke="#facc15" stroke-width="2" stroke-linejoin="round"'
DASHED = 'stroke="#fde047" stroke-width="2" stroke-dasharray="5,3"'
for name in ("regions", "plateau"):
    doc = json.loads((tmp / f"{name}.json").read_text(encoding="utf-8"))
    html = (tmp / f"{name}.html").read_text(encoding="utf-8")
    region = doc["best_region"]
    # The banner names the region with the number of its own polygons, which in the second
    # pair is not the number of polygons of the plateau.
    assert f"region <code>#R{region['index']}</code>" in html, "the banner does not name the best region"
    assert f"in {region['pieces']} polygons &middot; full optimal plateau" in html, name
    assert f"polygons in {doc['regions_count']} regions" in html, name
    # The other polygons of the best region are outlined solid, the rest of the plateau dashed,
    # and the inspector calls every one of them co-optimal.
    assert html.count(SOLID) == region["pieces"] - 1, (name, html.count(SOLID), region["pieces"])
    assert html.count(DASHED) == doc["optimal_cells_count"] - region["pieces"], name
    assert html.count("CO-OPTIMAL") == doc["optimal_cells_count"] - 1, (name, html.count("CO-OPTIMAL"))
    # The table starts with the optimal polygon and goes on with the rest of its region.
    rows = html.split("<tbody")[1].split("<tr")[1:]
    assert "OPTIMAL</span>" in rows[0] and "plateau</span>" not in rows[0], name
    in_region = {f'data-idx="{c}"' for c in region["cells"]}
    assert all(any(tag in row for tag in in_region) for row in rows[: region["pieces"]]), name
    assert "http://" not in html.replace("http://www.w3.org/", "") and "https://" not in html, "the page loads something"
best = cli_doc["best_region"]
exported = ffi.export_html(
    "tune2d", graph, axis_x="login_form_score", axis_y="domain_age_days", output="verdict",
    positive="impersonation", jsonl=jsonl,
)
assert exported["ok"] is True and f"region <code>#R{best['index']}</code>" in exported["html"], exported.get("error")
print(
    f"[m7]    the C interface returns the same {cli_doc['regions_count']} regions as the CLI, "
    "and both HTML exports name the best region"
)
PY

cat > "$TMPDIR_M7/c_m7.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

/* One record that is positive where x >= 1 and y >= 1. Both lines are extended across the box,
 * so the box is cut into four cells of which three hold the same answer: two regions. */
int main(void) {
    const char *req =
        "{\"graph\":{\"schema\":\"graphula/v1\",\"id\":\"c-m7\",\"title\":\"C M7\","
        "\"params\":[{\"name\":\"x\",\"min\":\"0\",\"max\":\"2\",\"default\":\"1\"},"
        "{\"name\":\"y\",\"min\":\"0\",\"max\":\"2\",\"default\":\"1\"},"
        "{\"name\":\"a\"},{\"name\":\"b\"}],"
        "\"circumstances\":[],"
        "\"nodes\":[{\"id\":\"v\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"and\",\"args\":["
        "{\"op\":\"cmp\",\"cmp\":\">=\",\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"param\",\"name\":\"a\"}},"
        "{\"op\":\"cmp\",\"cmp\":\">=\",\"lhs\":{\"op\":\"param\",\"name\":\"y\"},\"rhs\":{\"op\":\"param\",\"name\":\"b\"}}]},"
        "\"then\":{\"op\":\"sym\",\"value\":\"yes\"},\"else\":{\"op\":\"sym\",\"value\":\"no\"}}}]},"
        "\"axis_x\":\"x\",\"axis_y\":\"y\",\"output\":\"v\",\"positive\":\"yes\","
        "\"records\":[{\"id\":\"only\",\"params\":{\"a\":\"1\",\"b\":\"1\"},\"expected\":{\"v\":\"no\"}}]}";
    char *res = graphula_tune2d_json(req);
    const char *expected[] = {
        "\"ok\":true",
        "\"cells_count\":4",
        "\"regions_count\":2",
        "\"phantom_edges\":2",
        "\"pieces\":3",
        "{\"from\":\"negative\",\"id\":\"only\",\"to\":\"positive\"}",
    };
    for (size_t i = 0; i < sizeof(expected) / sizeof(expected[0]); i++) {
        if (!res || strstr(res, expected[i]) == NULL) {
            fprintf(stderr, "the response lacks %s: %s\n", expected[i], res ? res : "NULL");
            graphula_free_string(res);
            return 1;
        }
    }
    graphula_free_string(res);
    printf("[m7]    a C program reads two regions of four cells from graphula_tune2d_json\n");
    return 0;
}
EOF
cc -Wall -Wextra -Werror -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_M7/c_m7.c" -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" -o "$TMPDIR_M7/c_m7"
"$TMPDIR_M7/c_m7"

echo "[m7] 4. the reference sums are the ones hack/wide-vectors.py computes"
python3 -I -B hack/wide-vectors.py >"$TMPDIR_M7/wide-vectors.txt"
cmp -s "$TMPDIR_M7/wide-vectors.txt" crates/graphula-ir/tests/data/wide-vectors.txt \
  || fail "crates/graphula-ir/tests/data/wide-vectors.txt is not what hack/wide-vectors.py prints"
WIDE="$TMPDIR_M7/wide.log"
if ! "$CARGO" test -p graphula-ir --test wide_vectors -- --nocapture >"$WIDE" 2>&1; then
  cat "$WIDE" >&2
  fail "cargo test -p graphula-ir --test wide_vectors"
fi
echo "[m7]    $(wc -l <"$TMPDIR_M7/wide-vectors.txt" | tr -d ' ') reference sums regenerated and equal; $(sed -n 's/.*wide_vectors absorb: //p' "$WIDE")"

echo "[m7] 5. the benchmark completes its largest corpus with its counts of work in bounds"
BENCH="$TMPDIR_M7/bench.log"
if ! sh hack/bench.sh >"$BENCH" 2>&1; then
  cat "$BENCH" >&2
  fail "sh hack/bench.sh"
fi
# The last row of the table of counts is the largest corpus.
LARGEST="$(grep -E '^ +3,200 ' "$BENCH" || true)"
[ -n "$LARGEST" ] || { cat "$BENCH" >&2; fail "the benchmark printed no row for 3,200 records"; }
echo "[m7]    records, lines, cells, regions of the largest corpus: $(echo "$LARGEST" | awk '{print $1, $2, $3, $4}')"

echo "[m7] PASS"
