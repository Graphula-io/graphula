#!/bin/sh
# Acceptance gate for M12: Throughput of batches, bounded reports, and v0.3.0 release checks.
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

echo "[m12] 1. build CLI and FFI libraries"
"$CARGO" build --quiet -p graphula-cli -p graphula-ffi

echo "[m12] 2. verify v0.3.0 workspace/tag integrity, M12 streaming/sparse/border parity, and bench smoke"
PYTHONDONTWRITEBYTECODE=1 python3 -I -B - "$ROOT" <<'PY'
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile

root = pathlib.Path(sys.argv[1])
cli = str(root / "target" / "debug" / "graphula")
git_env = {**os.environ, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null"}

def fail(msg: str) -> None:
    raise AssertionError(msg)

def run_cli(args, expect=(0,)):
    res = subprocess.run([cli, *args], capture_output=True, text=True)
    if res.returncode not in expect:
        fail(f"command {' '.join(args)} exited {res.returncode} (expected {expect}):\n{res.stderr}")
    return res

# 1. Version & optional v0.3.0 annotated-tag checks.
cargo_toml = (root / "Cargo.toml").read_text(encoding="utf-8")
m_ver = re.search(r'(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$', cargo_toml)
if not m_ver:
    fail("workspace version missing from Cargo.toml")
workspace_version = f"{m_ver.group(1)}.{m_ver.group(2)}.{m_ver.group(3)}"
if tuple(int(g) for g in m_ver.groups()) < (0, 3, 0):
    fail(f"workspace version {workspace_version} is below 0.3.0")
ver_doc = json.loads(run_cli(["version", "--json"]).stdout)
if ver_doc.get("version") != workspace_version:
    fail(f"graphula version --json reported {ver_doc.get('version')!r}, expected {workspace_version!r}")

changelog = (root / "CHANGELOG.md").read_text(encoding="utf-8")
if "## [0.3.0]" not in changelog:
    fail("CHANGELOG.md is missing ## [0.3.0]")

tags = subprocess.run(
    ["git", "tag", "--list", "v0.3.0"],
    cwd=root, env=git_env, capture_output=True, text=True, check=True,
).stdout.split()
if "v0.3.0" in tags:
    tag_type = subprocess.run(
        ["git", "cat-file", "-t", "refs/tags/v0.3.0"],
        cwd=root, env=git_env, capture_output=True, text=True, check=True,
    ).stdout.strip()
    if tag_type != "tag":
        fail(f"refs/tags/v0.3.0 must be an annotated tag, got {tag_type}")
    peeled = subprocess.run(
        ["git", "rev-parse", "refs/tags/v0.3.0^{commit}"],
        cwd=root, env=git_env, capture_output=True, text=True, check=True,
    ).stdout.strip()
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        cwd=root, env=git_env, capture_output=True, text=True, check=True,
    ).stdout.strip()
    anc = subprocess.run(
        ["git", "merge-base", "--is-ancestor", peeled, head],
        cwd=root, env=git_env,
    )
    if anc.returncode != 0:
        fail(f"refs/tags/v0.3.0 points at {peeled}, which is not HEAD or an ancestor of HEAD")
    tagged_cargo = subprocess.run(
        ["git", "show", "refs/tags/v0.3.0:Cargo.toml"],
        cwd=root, env=git_env, capture_output=True, text=True, check=True,
    ).stdout
    if 'version = "0.3.0"' not in tagged_cargo:
        fail('refs/tags/v0.3.0:Cargo.toml does not declare version = "0.3.0"')
    print(f"[m12]   verified annotated tag v0.3.0 -> {peeled[:8]}")
else:
    print("[m12]   v0.3.0 tag not present yet (pre-tag check)")

# 2. Subcommand --help mentions M12 flags cleanly with exit 0.
batch_help = run_cli(["batch", "--help"]).stdout
if "--jsonl" not in batch_help or "--jobs" not in batch_help or "--fired-only" not in batch_help:
    fail("graphula batch --help is missing M12 streaming/sparse flags")
tune2d_help = run_cli(["tune2d", "--help"]).stdout
if "--max-border-records" not in tune2d_help or "--all-border-records" not in tune2d_help:
    fail("graphula tune2d --help is missing M12 border cap flags")

# 3. M12 §3.1 + §3.2: streaming --jsonl byte-identical across --jobs 1 & 4 and matching --json.
web_cat = str(root / "fixtures" / "web-categorization.json")
web_recs = str(root / "fixtures" / "web-categorization-sample.jsonl")
doc_out = json.loads(run_cli(["batch", web_cat, "--input", web_recs, "--json"]).stdout)
j1_out = run_cli(["batch", web_cat, "--input", web_recs, "--jsonl", "--jobs", "1"]).stdout
j4_out = run_cli(["batch", web_cat, "--input", web_recs, "--jsonl", "--jobs", "4"]).stdout
if j1_out != j4_out:
    fail("batch --jsonl --jobs 1 and --jobs 4 differ")
lines = [json.loads(line) for line in j1_out.strip().splitlines()]
if lines[:-1] != doc_out["items"]:
    fail("batch --jsonl items differ from batch --json items")
if lines[-1]["total_records"] != doc_out["total_records"]:
    fail("batch --jsonl summary total_records mismatch")

# 4. M12 §3.7: --fired-only parity on CLI & Python FFI + axis rejection.
sys.path.insert(0, str(root / "bindings" / "python"))
from graphula import GraphulaFFI

ext = ".dylib" if sys.platform == "darwin" else (".dll" if os.name == "nt" else ".so")
prefix = "" if os.name == "nt" else "lib"
ffi = GraphulaFFI(lib_path=root / "target" / "debug" / f"{prefix}graphula_ffi{ext}")

dc_path = root / "fixtures" / "derived-categorization.json"
dc_graph = json.loads(dc_path.read_text(encoding="utf-8"))
ev_full = json.loads(run_cli([
    "eval", str(dc_path), "--param", "anomaly_score=20", "--param", "trust_score=80",
    "--output", "derived_tags", "--output", "verdict", "--json",
]).stdout)
ev_sparse = json.loads(run_cli([
    "eval", str(dc_path), "--param", "anomaly_score=20", "--param", "trust_score=80",
    "--output", "derived_tags", "--output", "verdict", "--fired-only", "--json",
]).stdout)
if ev_sparse["outputs"] != ev_full["outputs"]:
    fail("--fired-only changed eval outputs")
if any(b.endswith(":off") for b in ev_sparse["active_branches"]):
    fail(f"--fired-only emitted :off branch: {ev_sparse['active_branches']}")
if len(ev_sparse["active_branches"]) >= len(ev_full["active_branches"]):
    fail("--fired-only did not shrink active_branches")
run_cli([
    "eval", str(dc_path), "--param", "anomaly_score=20", "--param", "trust_score=80",
    "--axis", "anomaly_score", "--fired-only", "--json",
], expect=(1,))

ffi_sparse = ffi.eval_point(
    dc_graph,
    params={"anomaly_score": "20", "trust_score": "80"},
    outputs=["derived_tags", "verdict"],
    fired_only=True,
)
if not ffi_sparse["ok"] or ffi_sparse["active_branches"] != ev_sparse["active_branches"]:
    fail(f"Python FFI eval_point(fired_only=True) mismatch: {ffi_sparse}")

# 5. M12 §3.5: bounded tune2d borders parity across CLI and Python FFI.
bi_path = root / "fixtures" / "brand-impersonation.json"
bi_jsonl_path = root / "fixtures" / "brand-impersonation-labeled.jsonl"
bi_graph = json.loads(bi_path.read_text(encoding="utf-8"))
bi_jsonl = bi_jsonl_path.read_text(encoding="utf-8")

t2_cap2 = json.loads(run_cli([
    "tune2d", str(bi_path), "--input", str(bi_jsonl_path),
    "--param-x", "lexical_similarity", "--param-y", "domain_age_days",
    "--output", "verdict", "--positive", "impersonation", "--objective", "precision",
    "--max-border-records", "2", "--json",
]).stdout)
t2_all = json.loads(run_cli([
    "tune2d", str(bi_path), "--input", str(bi_jsonl_path),
    "--param-x", "lexical_similarity", "--param-y", "domain_age_days",
    "--output", "verdict", "--positive", "impersonation", "--objective", "precision",
    "--all-border-records", "--json",
]).stdout)
if t2_cap2["max_border_records"] != 2 or t2_all["max_border_records"] is not None:
    fail("tune2d max_border_records field mismatch")
ffi_cap2 = ffi.tune2d(
    bi_graph, "lexical_similarity", "domain_age_days", "verdict", "impersonation",
    jsonl=bi_jsonl, objective="precision", max_border_records=2,
)
ffi_all = ffi.tune2d(
    bi_graph, "lexical_similarity", "domain_age_days", "verdict", "impersonation",
    jsonl=bi_jsonl, objective="precision", all_border_records=True,
)
if not ffi_cap2["ok"] or ffi_cap2["regions"] != t2_cap2["regions"]:
    fail("Python FFI tune2d(max_border_records=2) disagrees with CLI")
if not ffi_all["ok"] or ffi_all["regions"] != t2_all["regions"]:
    fail("Python FFI tune2d(all_border_records=True) disagrees with CLI")
run_cli([
    "tune2d", str(bi_path), "--input", str(bi_jsonl_path),
    "--param-x", "lexical_similarity", "--param-y", "domain_age_days",
    "--output", "verdict", "--positive", "impersonation",
    "--max-border-records", "2", "--all-border-records", "--json",
], expect=(1,))

# 6. Smoke-check hack/bench_m12.py --json on tiny synthetic inputs.
bench = subprocess.run(
    [
        sys.executable, "-B", str(root / "hack" / "bench_m12.py"),
        "--bin", cli,
        "--n-rules", "100",
        "--n-records", "200",
        "--sparse-rules", "100",
        "--sparse-records", "100",
        "--sparse-jobs", "2",
        "--tune2d-records", "100",
        "--tune2d-grid", "4",
        "--reps", "1",
        "--jobs", "1,2",
        "--json",
    ],
    capture_output=True, text=True, check=True,
)
bdoc = json.loads(bench.stdout)
if bdoc.get("schema") != "graphula.m12-bench/v1":
    fail(f"unexpected bench_m12 schema: {bdoc.get('schema')}")
for key in ("rules_eval", "batch", "sparse_fired_only", "tune2d_borders"):
    if key not in bdoc:
        fail(f"bench_m12 missing section {key}")
print("[m12]   streaming --jsonl/--jobs, --fired-only, bounded tune2d borders, FFI parity, and bench_m12.py smoke verified")
PY

echo "[m12] PASS"
