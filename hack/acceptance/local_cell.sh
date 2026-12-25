#!/bin/sh
# Local-cell parity and streaming batch acceptance gate:
# verifies CLI, --compact, --step-wall, set-valued inputs, Python ctypes FFI,
# C99 ABI header/library compilation, and streaming batch --jsonl --jobs parity.
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

TMPDIR_LC="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_LC"' EXIT
trap 'exit 130' INT TERM

echo "[local-cell] 1. build CLI and FFI libraries"
"$CARGO" build -p graphula-cli -p graphula-ffi --quiet
BIN="$ROOT/target/debug/graphula"

echo "[local-cell] 2. CLI <-> Python ctypes FFI parity (full, compact, step-wall, set-valued) + streaming batch"
python3 -I -B - "$ROOT" "$BIN" "$TMPDIR_LC" <<'PY'
import json
import os
import pathlib
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
cli = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])

sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")

ms_graph_path = root / "fixtures" / "multi-signal-scoring.json"
ms_graph_text = ms_graph_path.read_text(encoding="utf-8")

params = {
    "signal_a": "80",
    "signal_b": "40",
    "signal_c": "20",
    "signal_d": "10",
    "weight_a": "30",
    "weight_b": "25",
    "weight_c": "15",
    "alert_threshold": "50",
}
axes = ["weight_a", "weight_b", "weight_c", "alert_threshold"]
outputs = ["weighted_score", "verdict"]

cli_args = ["local-cell", str(ms_graph_path), "--axes", ",".join(axes)]
for k, v in params.items():
    cli_args += ["-p", f"{k}={v}"]
for o in outputs:
    cli_args += ["-o", o]

cli_full = json.loads(subprocess.check_output([cli] + cli_args + ["--json"], text=True))
ffi_full = ffi.local_cell(ms_graph_text, axes=axes, params=params, outputs=outputs)
assert ffi_full.pop("ok") is True
assert ffi_full == cli_full, "Python FFI local_cell diverged from CLI local-cell --json"

cli_compact = json.loads(
    subprocess.check_output([cli] + cli_args + ["--compact", "--json"], text=True)
)
ffi_compact = ffi.local_cell(
    ms_graph_text, axes=axes, params=params, outputs=outputs, compact=True
)
assert ffi_compact.pop("ok") is True
assert ffi_compact == cli_compact, "Python FFI compact local_cell diverged from CLI --compact --json"
assert ffi_compact["cell_id"] == ffi_full["cell_id"]
assert "axis_reaches" not in ffi_compact

policy_wall = next(w["id"] for w in cli_full["walls"] if not w["is_param_bound"])
cli_step = json.loads(
    subprocess.check_output(
        [cli] + cli_args + ["--step-wall", str(policy_wall), "--nudge", "1/100", "--json"],
        text=True,
    )
)
ffi_step = ffi.local_cell(
    ms_graph_text,
    axes=axes,
    params=params,
    outputs=outputs,
    step_wall=policy_wall,
    nudge="1/100",
)
assert ffi_step.pop("ok") is True
assert ffi_step == cli_step, "Python FFI step_wall diverged from CLI --step-wall"
assert ffi_step["same_cell"] is False

# Pure set-valued graph parity across CLI, Python FFI, cliffs, and explain
set_graph = {
    "schema": "graphula/v1",
    "id": "lc-set-gate",
    "title": "Set Local Cell Gate",
    "circumstances": [
        {
            "name": "scopes",
            "kind": "set",
            "values": ["web", "pay", "audit", "unused"],
            "default": ["web"],
        }
    ],
    "nodes": [
        {
            "id": "verdict",
            "expr": {
                "op": "when",
                "label": "pay_gate",
                "cond": {"op": "set_intersects", "name": "scopes", "values": ["pay"]},
                "then": {"op": "sym", "value": "encrypt"},
                "else": {"op": "sym", "value": "standard"},
            },
        }
    ],
}
set_graph_path = tmp / "set-graph.json"
set_graph_path.write_text(json.dumps(set_graph), encoding="utf-8")

ffi_set_lc = ffi.local_cell(set_graph, circumstances={"scopes": ["web"]})
assert ffi_set_lc.pop("ok") is True
cli_set_lc = json.loads(
    subprocess.check_output(
        [cli, "local-cell", str(set_graph_path), "-c", "scopes=web", "--json"], text=True
    )
)
assert ffi_set_lc == cli_set_lc
assert ffi_set_lc["active_set_axes"] == ["scopes"]
assert ffi_set_lc["set_axes"][0]["min_flip_distance"] == 1

# explain on 1-edit set flip must report borderline (not stable)
ffi_exp = ffi.explain(set_graph, circumstances={"scopes": ["web"]}, targets=["verdict==encrypt"])
assert ffi_exp["ok"] is True
assert ffi_exp["stability"] == "borderline", ffi_exp
assert ffi_exp["set_recommendation"]["distance"] == 1

# Strict TypeError checks in Python FFI local_cell
for bad in (
    lambda: ffi.local_cell(ms_graph_text, axes="weight_a"),
    lambda: ffi.local_cell(ms_graph_text, compact="yes"),
    lambda: ffi.local_cell(ms_graph_text, include_param_bounds=1),
    lambda: ffi.local_cell(ms_graph_text, step_wall=True),
    lambda: ffi.local_cell(ms_graph_text, step_wall=0, nudge=0.01),
):
    try:
        bad()
    except TypeError:
        pass
    else:
        raise AssertionError("expected TypeError for invalid Python FFI local_cell argument")

# Streaming batch --jsonl --jobs 1 vs --jobs 4 byte parity vs document --json
web_graph = str(root / "fixtures" / "web-categorization.json")
web_v2 = str(root / "fixtures" / "web-categorization-v2.json")
web_recs = str(root / "fixtures" / "web-categorization-sample.jsonl")
b_doc = json.loads(
    subprocess.check_output(
        [cli, "batch", web_graph, "--compare", web_v2, "--input", web_recs, "--output", "action", "--json"],
        text=True,
    )
)
s1 = subprocess.check_output(
    [cli, "batch", web_graph, "--compare", web_v2, "--input", web_recs, "--output", "action", "--jsonl", "--jobs", "1"]
)
s4 = subprocess.check_output(
    [cli, "batch", web_graph, "--compare", web_v2, "--input", web_recs, "--output", "action", "--jsonl", "--jobs", "4"]
)
assert s1 == s4, "streaming batch --jobs 1 vs --jobs 4 differed"
lines = [json.loads(ln) for ln in s1.decode("utf-8").splitlines() if ln.strip()]
assert lines[:-1] == b_doc["items"]
expected_summary = {k: v for k, v in b_doc.items() if k != "items"}
assert lines[-1] == expected_summary
print("[local-cell]    CLI, Python FFI, set-valued local-cell/explain, and streaming batch parity verified")
PY

echo "[local-cell] 3. C ABI header compile and smoke check (graphula_local_cell_json)"
cat > "$TMPDIR_LC/c_local_cell.c" <<'EOF'
#include <stdio.h>
#include <string.h>
#include "graphula.h"

int main(void) {
    const char *req =
        "{\"graph\":{\"schema\":\"graphula/v1\",\"id\":\"c-lc\",\"title\":\"C LocalCell\","
        "\"params\":["
        "{\"name\":\"x\",\"min\":\"0\",\"max\":\"100\",\"default\":\"20\"},"
        "{\"name\":\"y\",\"min\":\"0\",\"max\":\"100\",\"default\":\"10\"}"
        "],"
        "\"circumstances\":[],"
        "\"nodes\":[{\"id\":\"v\",\"expr\":{\"op\":\"when\",\"cond\":{\"op\":\"cmp\",\"cmp\":\">=\","
        "\"lhs\":{\"op\":\"add\",\"lhs\":{\"op\":\"param\",\"name\":\"x\"},\"rhs\":{\"op\":\"param\",\"name\":\"y\"}},"
        "\"rhs\":{\"op\":\"const\",\"value\":\"50\"}},\"then\":{\"op\":\"sym\",\"value\":\"high\"},\"else\":{\"op\":\"sym\",\"value\":\"low\"}}}]},"
        "\"axes\":[\"x\",\"y\"],\"outputs\":[\"v\"],\"compact\":false}";
    char *r1 = graphula_local_cell_json(req);
    if (!r1 || strstr(r1, "\"ok\":true") == NULL || strstr(r1, "\"kind\":\"local_cell\"") == NULL
        || strstr(r1, "\"linf_radius\":\"10\"") == NULL) {
        fprintf(stderr, "unexpected graphula_local_cell_json response: %s\n", r1 ? r1 : "NULL");
        graphula_free_string(r1);
        return 1;
    }
    graphula_free_string(r1);
    printf("[local-cell]    C ABI graphula_local_cell_json verified\n");
    return 0;
}
EOF

cc -Wall -Wextra -Werror -I"$ROOT/crates/graphula-ffi/include" \
  "$TMPDIR_LC/c_local_cell.c" -L"$ROOT/target/debug" -lgraphula_ffi \
  -Wl,-rpath,"$ROOT/target/debug" -o "$TMPDIR_LC/c_local_cell"
"$TMPDIR_LC/c_local_cell"

echo "[local-cell] PASS"
