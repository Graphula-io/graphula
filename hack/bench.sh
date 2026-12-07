#!/bin/sh
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

echo "==> [bench] building --release graphula-cli and graphula-ffi"
"$CARGO" build --release -p graphula-cli -p graphula-ffi --quiet

BIN="$ROOT/target/release/graphula"
# A binary that was just built starts slowly the first time, by 200 to 300 ms where this was
# measured, and the build above leaves a new file even when nothing changed. It is started once
# here so that the first workload is not charged for it.
"$BIN" version >/dev/null
TMPDIR_BENCH="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_BENCH"' EXIT
trap 'exit 130' INT TERM

python3 -I -B - "$ROOT" "$BIN" "$TMPDIR_BENCH" <<'PY'
from fractions import Fraction
import json
import os
import pathlib
import random
import subprocess
import sys
import time

root = pathlib.Path(sys.argv[1])
cli_bin = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])

rng = random.Random(20261201)

# 1. Deterministic 10,000-record synthetic web-categorization corpus
web_10k_path = tmp / "web-10k.jsonl"
web_lines = []
for i in range(10_000):
    bucket = i % 50
    circ = {"known_publisher": "false", "has_credential_form": "false"}
    if bucket == 48:
        circ = {"scheme_supported": "unsupported"}
    elif bucket == 47:
        circ = {"policy_override": "blocklist"}
    elif bucket == 46:
        circ = {"policy_override": "allowlist", "has_credential_form": "true"}
    elif bucket < 15:
        circ = {"known_publisher": "true", "has_credential_form": "false"}
    elif bucket < 28:
        circ = {"known_publisher": "false", "has_credential_form": "true"}

    params = {
        "lexical_entropy": str(rng.randint(5, 95)),
        "domain_age_days": None if bucket == 49 else str(rng.randint(1, 3000)),
        "brand_similarity": str(rng.randint(0, 95)),
        "outbound_link_ratio": str(rng.randint(5, 90)),
        "commerce_signal": str(rng.randint(0, 95)),
        "editorial_signal": str(rng.randint(0, 95)),
        "script_obfuscation": str(rng.randint(0, 95)),
        "reputation_score": str(rng.randint(0, 100)),
    }
    web_lines.append(
        json.dumps(
            {"id": f"web-{i:05d}", "circumstances": circ, "params": params},
            separators=(",", ":"),
        )
    )
web_10k_text = "\n".join(web_lines) + "\n"
web_10k_path.write_text(web_10k_text, encoding="utf-8")


def gen_brand_labeled(count: int, seed: int) -> str:
    r = random.Random(seed)
    lines = []
    for i in range(count):
        mod = i % 100
        if mod == 99:
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "none",
                    "tld_tier": "standard",
                    "content_availability": "unreachable",
                },
                "params": {
                    "visual_similarity": "80",
                    "lexical_similarity": "80",
                    "login_form_score": "50",
                    "domain_age_days": "10",
                    "cert_age_days": "5",
                    "hosting_trust": "20",
                },
                "expected": {"verdict": "benign"},
            }
        elif mod == 98:
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "none",
                    "tld_tier": "standard",
                    "content_availability": "rendered",
                },
                "params": {
                    "visual_similarity": None,
                    "lexical_similarity": "75",
                    "login_form_score": "60",
                    "domain_age_days": "20",
                    "cert_age_days": "10",
                    "hosting_trust": "30",
                },
                "expected": {"verdict": "impersonation"},
            }
        elif mod == 97:
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "verified_owner",
                    "tld_tier": "standard",
                    "content_availability": "rendered",
                },
                "params": {
                    "visual_similarity": "96",
                    "lexical_similarity": "95",
                    "login_form_score": "90",
                    "domain_age_days": "2500",
                    "cert_age_days": "60",
                    "hosting_trust": "95",
                },
                "expected": {"verdict": "benign"},
            }
        elif mod < 45:
            # Positive impersonation examples (high visual similarity)
            vis = r.randint(76, 98)
            lex = r.randint(52, 90)
            login = r.randint(60, 95)
            age = r.randint(2, 48)
            cert = r.randint(1, 25)
            trust = r.randint(5, 30)
            tld = "high_abuse" if (i % 3 == 0) else "standard"
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "none",
                    "tld_tier": tld,
                    "content_availability": "rendered",
                },
                "params": {
                    "visual_similarity": str(vis),
                    "lexical_similarity": str(lex),
                    "login_form_score": str(login),
                    "domain_age_days": str(age),
                    "cert_age_days": str(cert),
                    "hosting_trust": str(trust),
                },
                "expected": {"verdict": "impersonation"},
            }
        elif mod < 48:
            # Realistic near-miss lexical-heavy benign examples (exercises error forensics)
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "none",
                    "tld_tier": "standard",
                    "content_availability": "rendered",
                },
                "params": {
                    "visual_similarity": str(r.randint(40, 48)),
                    "lexical_similarity": str(r.randint(82, 90)),
                    "login_form_score": str(r.randint(66, 74)),
                    "domain_age_days": str(r.randint(35, 65)),
                    "cert_age_days": str(r.randint(8, 13)),
                    "hosting_trust": str(r.randint(12, 22)),
                },
                "expected": {"verdict": "benign"},
            }
        else:
            # Clear benign examples
            vis = r.randint(5, 50)
            lex = r.randint(5, 55)
            login = r.randint(0, 35)
            age = r.randint(120, 3000)
            cert = r.randint(30, 300)
            trust = r.randint(50, 98)
            rec = {
                "id": f"brand-{i:04d}",
                "circumstances": {
                    "allowlist_status": "none",
                    "tld_tier": "standard",
                    "content_availability": "rendered",
                },
                "params": {
                    "visual_similarity": str(vis),
                    "lexical_similarity": str(lex),
                    "login_form_score": str(login),
                    "domain_age_days": str(age),
                    "cert_age_days": str(cert),
                    "hosting_trust": str(trust),
                },
                "expected": {"verdict": "benign"},
            }
        lines.append(json.dumps(rec, separators=(",", ":")))
    return "\n".join(lines) + "\n"


brand_2k_path = tmp / "brand-2k.jsonl"
brand_2k_path.write_text(gen_brand_labeled(2_000, 20261202), encoding="utf-8")

brand_200_path = tmp / "brand-200.jsonl"
brand_200_path.write_text(gen_brand_labeled(200, 20261203), encoding="utf-8")

results = []

# Benchmark 1: graphula batch on 10,000 web-categorization records
out_batch = tmp / "batch-10k.json"
t0 = time.perf_counter()
with open(out_batch, "wb") as f:
    subprocess.run(
        [
            cli_bin,
            "batch",
            str(root / "fixtures" / "web-categorization.json"),
            "--input",
            str(web_10k_path),
            "--output",
            "risk_score",
            "--output",
            "content_category",
            "--output",
            "action",
            "--json",
        ],
        stdout=f,
        check=True,
    )
dt = time.perf_counter() - t0
batch_doc = json.loads(out_batch.read_text(encoding="utf-8"))
assert batch_doc["total_records"] == 10_000
results.append(("CLI batch (web-categorization)", 10_000, dt, "3 outputs, --json"))

# Benchmark 2: graphula calibrate on 2,000 labeled brand-impersonation records
out_cal = tmp / "cal-2k.json"
t0 = time.perf_counter()
with open(out_cal, "wb") as f:
    subprocess.run(
        [
            cli_bin,
            "calibrate",
            str(root / "fixtures" / "brand-impersonation.json"),
            "--input",
            str(brand_2k_path),
            "--output",
            "verdict",
            "--positive",
            "impersonation",
            "--json",
        ],
        stdout=f,
        check=True,
    )
dt = time.perf_counter() - t0
cal_doc = json.loads(out_cal.read_text(encoding="utf-8"))
assert cal_doc["primary"]["labeled_records"] == 2_000
n_err = len(cal_doc["primary"]["error_forensics"])
results.append(("CLI calibrate (brand-impersonation)", 2_000, dt, f"{n_err} forensic errors"))

# Benchmark 3: graphula tune on 200 labeled brand-impersonation records
out_tune = tmp / "tune-200.json"
t0 = time.perf_counter()
with open(out_tune, "wb") as f:
    subprocess.run(
        [
            cli_bin,
            "tune",
            str(root / "fixtures" / "brand-impersonation.json"),
            "--input",
            str(brand_200_path),
            "--param",
            "visual_weight",
            "--output",
            "verdict",
            "--positive",
            "impersonation",
            "--objective",
            "f1",
            "--json",
        ],
        stdout=f,
        check=True,
    )
dt = time.perf_counter() - t0
tune_doc = json.loads(out_tune.read_text(encoding="utf-8"))
assert tune_doc["evaluated_records"] == 200
results.append(("CLI tune 1D (visual_weight)", 200, dt, f"{len(tune_doc['intervals'])} exact intervals"))

# Benchmark 4: graphula tune2d on fixtures/brand-impersonation-labeled.jsonl
out_tune2d = tmp / "tune2d-20.json"
t0 = time.perf_counter()
with open(out_tune2d, "wb") as f:
    subprocess.run(
        [
            cli_bin,
            "tune2d",
            str(root / "fixtures" / "brand-impersonation.json"),
            "--input",
            str(root / "fixtures" / "brand-impersonation-labeled.jsonl"),
            "--param-x",
            "impersonation_threshold",
            "--param-y",
            "visual_weight",
            "--output",
            "verdict",
            "--positive",
            "impersonation",
            "--objective",
            "f1",
            "--json",
        ],
        stdout=f,
        check=True,
    )
dt = time.perf_counter() - t0
t2_doc = json.loads(out_tune2d.read_text(encoding="utf-8"))
assert t2_doc["evaluated_records"] == 20 and Fraction(t2_doc["best"]["f1"]) == Fraction(1)
results.append((
    "CLI tune2d (threshold x weight)",
    20,
    dt,
    f"{t2_doc['cells_count']} exact polygons, F1=1",
))

# Benchmark 4b: graphula tune2d on generated corpora of increasing size. The counts of work
# come from the report and are the same on any machine. Wall-clock time is printed for
# information and nothing is asserted about it.
tune2d_scaling = []
for n_records in (50, 200, 800, 3200):
    corpus_path = tmp / f"brand-labeled-{n_records}.jsonl"
    corpus_path.write_text(gen_brand_labeled(n_records, 20261207), encoding="utf-8")
    out_path = tmp / f"tune2d-{n_records}.json"
    t0 = time.perf_counter()
    with open(out_path, "wb") as f:
        subprocess.run(
            [
                cli_bin,
                "tune2d",
                str(root / "fixtures" / "brand-impersonation.json"),
                "--input",
                str(corpus_path),
                "--param-x",
                "impersonation_threshold",
                "--param-y",
                "visual_weight",
                "--output",
                "verdict",
                "--positive",
                "impersonation",
                "--objective",
                "f1",
                "--json",
            ],
            stdout=f,
            check=True,
        )
    dt = time.perf_counter() - t0
    doc = json.loads(out_path.read_text(encoding="utf-8"))
    counters = doc["counters"]
    lines = doc["separating_lines_count"]
    assert doc["evaluated_records"] == n_records, doc["evaluated_records"]
    assert counters["cells"] == doc["cells_count"]
    assert counters["record_classifications"] == n_records and counters["point_evaluations"] == 0
    assert counters["peak_active_cells"] <= lines + 1, counters
    assert counters["peak_queued_events"] <= 3 * (lines + 4), counters
    # With F1 as the objective the plateau of these corpora sums inside i128, and so does the
    # area of every region.
    assert counters["wide_sums"] == 0, counters
    # Regions: counted whether or not they are listed, never more than the cells, and held
    # open by the sweep in no greater number than the cells its line crosses.
    assert counters["regions"] == doc["regions_count"], counters
    assert 1 <= doc["regions_count"] <= doc["cells_count"], doc["regions_count"]
    assert counters["phantom_edges"] <= counters["dual_edges"], counters
    assert 1 <= counters["peak_open_regions"] <= counters["peak_active_cells"], counters
    assert len(doc["regions"]) == (doc["regions_count"] if doc["cells_listed"] else 0)
    # The cell reported as best is the one its region gives as its largest.
    best_region = doc["best_region"]
    assert best_region is not None and best_region["largest_cell"] == doc["best"]
    assert len(best_region["cells"]) == (best_region["pieces"] if doc["cells_listed"] else 0)
    # On these corpora every record changes class along one whole line, so no edge is phantom:
    # every cell is a region of one piece, and the sweep holds as many open sets as open cells.
    assert counters["phantom_edges"] == 0 and doc["regions_count"] == doc["cells_count"], counters
    assert best_region["pieces"] == 1 and doc["optimal_regions_count"] == doc["optimal_cells_count"]
    assert counters["peak_open_regions"] == counters["peak_active_cells"], counters
    tune2d_scaling.append((n_records, lines, doc["cells_listed"], counters, dt))

# The C ABI must report the same counts as the CLI, also when the cells are not listed.
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
release_lib = root / "target" / "release" / f"{prefix}graphula_ffi{ext}"
ffi = GraphulaFFI(lib_path=release_lib)
brand_graph = json.loads((root / "fixtures" / "brand-impersonation.json").read_text(encoding="utf-8"))
for n_records in (50, 800):
    cli_doc = json.loads((tmp / f"tune2d-{n_records}.json").read_text(encoding="utf-8"))
    ffi_doc = ffi.tune2d(
        brand_graph,
        "impersonation_threshold",
        "visual_weight",
        "verdict",
        "impersonation",
        jsonl=(tmp / f"brand-labeled-{n_records}.jsonl").read_text(encoding="utf-8"),
        objective="f1",
    )
    assert ffi_doc["ok"] is True, ffi_doc
    for key in (
        "counters",
        "cells_count",
        "cells_listed",
        "optimal_area_fraction",
        "optimal_cells_count",
        "regions_count",
        "optimal_regions_count",
        "best_region",
        "regions",
    ):
        assert ffi_doc[key] == cli_doc[key], (n_records, key)
    assert len(ffi_doc["cells"]) == len(cli_doc["cells"]) == (cli_doc["cells_count"] if cli_doc["cells_listed"] else 0)
unlisted = json.loads((tmp / "tune2d-800.json").read_text(encoding="utf-8"))
assert unlisted["cells_listed"] is False

# The text report of a run that lists nothing says so, and names no region by number.
unlisted_text = subprocess.run(
    [
        cli_bin,
        "tune2d",
        str(root / "fixtures" / "brand-impersonation.json"),
        "--input",
        str(tmp / "brand-labeled-800.jsonl"),
        "--param-x",
        "impersonation_threshold",
        "--param-y",
        "visual_weight",
        "--output",
        "verdict",
        "--positive",
        "impersonation",
        "--objective",
        "f1",
    ],
    capture_output=True,
    text=True,
    check=True,
).stdout
assert f"Regions: {unlisted['regions_count']} (" in unlisted_text, unlisted_text
assert "The cells and the regions are not listed" in unlisted_text
assert "  Its region: " in unlisted_text and " in 1 polygon, " in unlisted_text, unlisted_text
assert "its borders are not given: the cells are not listed" in unlisted_text
assert "Region #R" not in unlisted_text and "borders #R" not in unlisted_text

# Benchmark 5: Python ctypes ffi.batch on 10,000 web-categorization records
web_graph = json.loads((root / "fixtures" / "web-categorization.json").read_text(encoding="utf-8"))

t0 = time.perf_counter()
ffi_res = ffi.batch(
    web_graph,
    jsonl=web_10k_text,
    outputs=["risk_score", "content_category", "action"],
)
dt = time.perf_counter() - t0
assert ffi_res["ok"] is True and ffi_res["total_records"] == 10_000
results.append(("Python ctypes ffi.batch (10k)", 10_000, dt, "3 outputs via release FFI"))

print()
print("Graphula Release Throughput Benchmark (100% exact i128 Rational, zero floats)")
print("=" * 96)
print(f"{'Workload':<38} {'Records':>8} {'Wall (ms)':>11} {'Rows/sec':>12}  Detail")
print("-" * 96)
for name, count, sec, detail in results:
    ms = sec * 1000.0
    rps = count / sec if sec > 0 else 0.0
    print(f"{name:<38} {count:>8,d} {ms:>11.2f} {rps:>12,.1f}  {detail}")
print("=" * 96)

print()
print("Exact 2D tuning on generated corpora: counts of work (machine-independent), then wall-clock")
print("=" * 152)
print(
    f"{'Records':>8} {'Lines':>6} {'Cells':>9} {'Regions':>9} {'Listed':>7} {'Shared edges':>13} {'Phantom edges':>14} "
    f"{'Class changes':>14} {'Records read':>13} {'Point evals':>12} {'Peak cells':>11} {'Peak regions':>13} "
    f"{'Peak queue':>11} {'Wall (ms)':>10}"
)
print("-" * 152)
for n_records, lines, listed, c, sec in tune2d_scaling:
    print(
        f"{n_records:>8,d} {lines:>6,d} {c['cells']:>9,d} {c['regions']:>9,d} {('yes' if listed else 'no'):>7} "
        f"{c['dual_edges']:>13,d} {c['phantom_edges']:>14,d} {c['owner_updates']:>14,d} "
        f"{c['record_classifications']:>13,d} {c['point_evaluations']:>12,d} {c['peak_active_cells']:>11,d} "
        f"{c['peak_open_regions']:>13,d} {c['peak_queued_events']:>11,d} {sec * 1000.0:>10.2f}"
    )
print("=" * 152)
PY
