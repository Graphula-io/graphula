#!/bin/sh
# M11 acceptance: lineage page, plain opening sentence, limitations reproduced,
# and every shell command shown in README.md (except the delegated sh hack/ci.sh,
# which this gate must not re-enter).
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

TMPDIR_M11="$(mktemp -d)"
HTML_PREEXISTED=0
if [ -e "$ROOT/tune-weight.html" ]; then
  HTML_PREEXISTED=1
fi
trap 'rm -rf "$TMPDIR_M11"; if [ "$HTML_PREEXISTED" -eq 0 ]; then rm -f "$ROOT/tune-weight.html"; fi' EXIT
trap 'exit 130' INT TERM

echo "[m11] 1. build CLI"
"$CARGO" build -p graphula-cli --quiet
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/debug/graphula"

echo "[m11] 2. lineage, sentence, limitations, and README commands"
python3 -I -B - "$ROOT" "$BIN" "$TMPDIR_M11" "$CARGO" <<'PY'
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys
from fractions import Fraction

root = pathlib.Path(sys.argv[1])
cli = sys.argv[2]
tmp = pathlib.Path(sys.argv[3])
cargo = sys.argv[4]

SENTENCE = (
    "Graphula reads a set of if-then rules and shows the exact ranges of inputs "
    "where the answer stays the same, and which settings make those rules agree "
    "with examples you have already labeled."
)
JARGON = re.compile(
    r"\b(i128|hyperplane|Pareto|polytope|IEEE|discretization|epistemic|rational|DAG|affine)\b",
    re.I,
)
SCOPE = "optimal along the searched directions (not a global optimum over >2 parameters)"
HEADINGS = [
    "Exact 1D lines and 2D slices only",
    "Affine expressions along active sweep axes",
    "1D segment cap",
    "Integer-backed rational bounds",
    "Oracle bounds",
    "Oracle verification tested on synthetic stub",
    "Multi-parameter continuous tuning",
    "2D tuning can still make many cells",
    "2D cells are finer than the regions they describe",
    "2D results describe cell interiors",
    "Max-margin witness coordinates stay in `i128`",
    "Margin floors and held-out scores",
    "Deterministic unstratified k-fold order",
    "A node that is not affine along the swept axis fails the whole sweep",
    "Every operand of `and` and `or` is evaluated unless a guard prunes it",
    "A regime lists the union of its outputs' active branches",
    "Unlabelled `first_match` cases are recorded by bare name",
    "Provenance where a `brackets` input is exactly zero",
    "Synthetic fixtures only",
    "Packaging status",
]


def fail(msg):
    raise AssertionError(msg)


def run(args, expect=(0,)):
    proc = subprocess.run([cli] + args, capture_output=True, text=True, check=False)
    if proc.returncode not in expect:
        fail(
            f"CLI exited {proc.returncode} (expected {expect}): {' '.join(args)}\n"
            f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}"
        )
    return proc


def write_graph(name, params, nodes):
    doc = {
        "schema": "graphula/v1",
        "id": name,
        "title": name,
        "params": [
            {
                "name": n,
                "unit": "score",
                "min": lo,
                "max": hi,
                "default": default,
            }
            for n, lo, hi, default in params
        ],
        "nodes": [{"id": nid, "expr": expr} for nid, expr in nodes],
    }
    path = tmp / f"{name}.json"
    path.write_text(json.dumps(doc), encoding="utf-8")
    return str(path)


def P(name):
    return {"op": "param", "name": name}


def C(value):
    return {"op": "const", "value": str(value)}


def SYM(value):
    return {"op": "sym", "value": value}


def CMP(op, lhs, rhs):
    return {"op": "cmp", "cmp": op, "lhs": lhs, "rhs": rhs}


def WHEN(cond, then, els, label=None):
    expr = {"op": "when", "cond": cond, "then": then, "else": els}
    if label:
        expr["label"] = label
    return expr


def AND(args):
    return {"op": "and", "args": args}


def MUL(lhs, rhs):
    return {"op": "mul", "lhs": lhs, "rhs": rhs}


def ADD(lhs, rhs):
    return {"op": "add", "lhs": lhs, "rhs": rhs}


def labeled(rows):
    path = tmp / f"rows-{len(list(tmp.glob('rows-*.jsonl')))}.jsonl"
    lines = []
    for i, (params, expected) in enumerate(rows, start=1):
        lines.append(
            json.dumps(
                {
                    "id": f"r{i}",
                    "params": {k: str(v) for k, v in params.items()},
                    "expected": expected,
                }
            )
        )
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return str(path)


def sym_of(point, node):
    out = point["outputs"][node]
    if out.get("status") != "determined" or out.get("type") != "sym":
        fail(f"{node} is not a determined symbol: {out}")
    return out["sym"]


def contains(interval, value):
    lo = Fraction(interval["lo"])
    hi = Fraction(interval["hi"])
    got = Fraction(value)
    if got < lo or got > hi:
        return False
    if got == lo and not interval["lo_inclusive"]:
        return False
    if got == hi and not interval["hi_inclusive"]:
        return False
    return True


# --- lineage and the plain sentence ---
lineage_path = root / "docs" / "lineage.md"
if not lineage_path.is_file():
    fail("docs/lineage.md is missing")
lineage = lineage_path.read_text(encoding="utf-8")
design = (root / "docs" / "DESIGN.md").read_text(encoding="utf-8")
section = design.split("## 2.", 1)[0]
if "## 1." not in section or "lineage.md" not in section:
    fail("docs/DESIGN.md §1 does not link lineage.md")
if lineage.count("## ") < 2:
    fail("lineage page needs both discretization and tuning sections")
if lineage.lower().count("established") < 2 or lineage.count("What Graphula adds") < 2:
    fail("lineage page must separate established technique from what Graphula adds, twice")
sections = [part for part in re.split(r"(?=^### S\d+\.)", lineage, flags=re.M) if part.startswith("### S")]
if len(sections) < 10:
    fail(f"expected at least 10 sourced citations, found {len(sections)}")
PRIVATE_PATHS = ("/home/", "/Users/", "C:\\Users\\", "~/Development", "~/Documents")
EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
for section in sections:
    heading = section.splitlines()[0]
    m_num = re.match(r"^### S(\d+)\.", heading)
    if not m_num:
        fail(f"unexpected lineage citation heading: {heading}")
    s_num = int(m_num.group(1))
    dated = re.search(r"^Checked: (\d{4}-\d{2}-\d{2})\b", section, re.M)
    if not dated:
        fail(f"{heading} has no Checked date")
    if s_num <= 11 and dated.group(1) != "2026-12-11":
        fail(f"{heading} check date {dated.group(1)} is not the day the source was opened")
    if not re.search(r"https?://\S+", section[dated.start() :]):
        fail(f"{heading} does not name a source URL next to its check date")
for banned in ("TODO", "TBD", "UNKNOWN") + PRIVATE_PATHS:
    if banned in lineage:
        fail(f"lineage page contains {banned}")
if EMAIL_RE.search(lineage):
    fail("lineage page contains an email address")

readme = (root / "README.md").read_text(encoding="utf-8")
user_readme = (root / "docs" / "user" / "README.md").read_text(encoding="utf-8")
if SENTENCE not in readme.splitlines() or SENTENCE not in user_readme.splitlines():
    fail("the plain opening sentence is missing from README.md or docs/user/README.md")
if JARGON.search(SENTENCE):
    fail("the plain opening sentence uses jargon")
older = readme.find("**Graphula** reads the rules inside")
if older < 0 or readme.find(SENTENCE) > older:
    fail("README.md must open with the plain sentence before the longer description")

cargo_toml = (root / "Cargo.toml").read_text(encoding="utf-8")
m_ver = re.search(r'(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"\s*$', cargo_toml)
if not m_ver:
    fail("workspace version missing from Cargo.toml")
workspace_version = f"{m_ver.group(1)}.{m_ver.group(2)}.{m_ver.group(3)}"
if tuple(int(g) for g in m_ver.groups()) < (0, 2, 0):
    fail(f"workspace version {workspace_version} is below 0.2.0")
ver_doc = json.loads(run(["version", "--json"]).stdout)
if ver_doc.get("version") != workspace_version:
    fail(f"graphula version --json reported {ver_doc.get('version')!r}, expected {workspace_version!r}")
for crate in (root / "crates").glob("*/Cargo.toml"):
    text = crate.read_text(encoding="utf-8")
    if "version.workspace = true" not in text:
        fail(f"{crate} does not inherit the workspace version")
git_env = {**os.environ, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null"}
tags = subprocess.run(
    ["git", "tag", "--list", "v0.2.0", "v0.1.0"],
    cwd=root,
    env=git_env,
    capture_output=True,
    text=True,
    check=True,
).stdout.split()
if "v0.2.0" in tags:
    tag_type = subprocess.run(
        ["git", "cat-file", "-t", "refs/tags/v0.2.0"],
        cwd=root,
        env=git_env,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    if tag_type != "tag":
        fail(f"refs/tags/v0.2.0 must be an annotated tag, got {tag_type}")
    peeled = subprocess.run(
        ["git", "rev-parse", "refs/tags/v0.2.0^{commit}"],
        cwd=root,
        env=git_env,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        cwd=root,
        env=git_env,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    ancestor = subprocess.run(
        ["git", "merge-base", "--is-ancestor", peeled, head],
        cwd=root,
        env=git_env,
    )
    if ancestor.returncode != 0:
        fail(
            "git tag v0.2.0 points at "
            + peeled
            + ", which is not HEAD or an ancestor of it"
        )
    tagged_cargo = subprocess.run(
        ["git", "show", "refs/tags/v0.2.0:Cargo.toml"],
        cwd=root,
        env=git_env,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    if 'version = "0.2.0"' not in tagged_cargo:
        fail("refs/tags/v0.2.0:Cargo.toml does not declare version = \"0.2.0\"")
    tagged_lineage = subprocess.run(
        ["git", "cat-file", "-e", "refs/tags/v0.2.0:docs/lineage.md"],
        cwd=root,
        env=git_env,
    )
    if tagged_lineage.returncode != 0:
        fail("refs/tags/v0.2.0 is missing docs/lineage.md")
else:
    print("[m11] v0.2.0 tag not present yet (pre-tag check)")
if "v0.1.0" not in tags:
    fail("git tag v0.1.0 is missing; hack/acceptance/m6.sh archives it")
show = subprocess.run(
    ["git", "show", "origin/gh-pages:index.html"],
    cwd=root,
    env=git_env,
    capture_output=True,
    text=True,
    check=False,
)
if show.returncode == 0:
    print(
        "[m11] gh-pages landing inspected; plain sentence present:",
        SENTENCE in show.stdout,
    )
else:
    print("[m11] origin/gh-pages index is not in this clone; hosted landing left unchanged")

# --- limitations page, then each concrete limit ---
limits = (root / "docs" / "user" / "limitations.md").read_text(encoding="utf-8")
for heading in HEADINGS:
    if f"**{heading}" not in limits:
        fail(f"limitations.md is missing heading: {heading}")
if "On `main`" in limits:
    fail("limitations.md still says On main")
for token in (
    "1000000",
    "1048576",
    "16777216",
    "2048",
    "60 s",
    "64 MiB",
    "1,000,000",
    "NonAffineSweep",
    "min_margin must be non-negative",
    "i % k",
    "rule change",
    "zero",
    "tier",
    "v0.1.0",
    "0.2.0",
    "names that release",
    "PyPI",
    "4.7%",
    "4.0%",
    "87.77 MB",
    SCOPE,
    "craneq_oracle_stub.py",
):
    if token not in limits and token not in limits.replace("\\", ""):
        # SCOPE is plain in the descent bullet; the page may wrap it in markdown/LaTeX.
        if (
            token == SCOPE
            and "optimal along the searched directions" in limits
            and re.search(r"not a global optimum over \$?>2\$? parameters", limits)
        ):
            continue
        fail(f"limitations.md is missing {token}")
if not (root / "hack" / "acceptance" / "craneq_oracle_stub.py").is_file():
    fail("synthetic oracle stub is missing")

def source_has(rel, pattern):
    text = (root / rel).read_text(encoding="utf-8")
    if not re.search(pattern, text):
        fail(f"{rel} does not match {pattern}")


source_has("crates/graphula-core/src/pwa.rs", r"MAX_SEGMENTS_1D:\s*usize\s*=\s*1_000_000")
source_has("crates/graphula-core/src/oracle.rs", r"ORACLE_TIMEOUT:\s*Duration\s*=\s*Duration::from_secs\(60\)")
source_has("crates/graphula-core/src/oracle.rs", r"ORACLE_MAX_STDOUT_BYTES:\s*usize\s*=\s*64\s*\*\s*1024\s*\*\s*1024")
source_has("crates/graphula-core/src/oracle.rs", r"MAX_PROBE_DEPTH:\s*usize\s*=\s*16")
source_has("crates/graphula-core/src/poly2d.rs", r"DEFAULT_MAX_CELLS_2D:\s*usize\s*=\s*2048")
source_has("crates/graphula-core/src/poly2d.rs", r"MAX_CELLS_CEILING:\s*usize\s*=\s*1_000_000")
source_has("crates/graphula-core/src/tune2d.rs", r"MAX_LISTED_TUNE_CELLS_2D:\s*usize\s*=\s*2048")
source_has("crates/graphula-core/src/tune2d.rs", r"DEFAULT_MAX_TUNE_CELLS_2D:\s*usize\s*=\s*1\s*<<\s*20")
source_has("crates/graphula-core/src/tune2d.rs", r"MAX_TUNE_CELLS_CEILING:\s*usize\s*=\s*1\s*<<\s*24")
source_has("crates/graphula-core/src/validation.rs", r"pos\s*%\s*k\s*==\s*f")
source_has("crates/graphula-core/src/margin.rs", r"fn denorm_point[\s\S]{0,400}\.to_rational\(\)[\s\S]{0,120}RationalError::Overflow")
source_has("crates/graphula-core/src/descent.rs", re.escape(SCOPE))

probe = run(["probe", "--max-depth", "17"], expect=(1,))
if "16" not in probe.stderr:
    fail(f"probe --max-depth 17 did not name the ceiling:\n{probe.stderr}")
over_atlas = run(
    ["atlas2d", "missing.json", "--axis-x", "a", "--axis-y", "b", "--max-cells", "1000001"],
    expect=(1,),
)
if "1000000" not in over_atlas.stderr:
    fail(over_atlas.stderr)
over_tune = run(
    ["tune2d", "missing.json", "--param-x", "a", "--param-y", "b", "--max-cells", "16777217"],
    expect=(1,),
)
if "16777216" not in over_tune.stderr:
    fail(over_tune.stderr)

dead = write_graph(
    "dead-product",
    [("a", "0", "10", "0")],
    [
        ("dead", MUL(P("a"), P("a"))),
        ("out", P("a")),
    ],
)
dead_run = run(["atlas", dead, "--axis", "a", "--min", "0", "--max", "10", "--output", "out"], expect=(1,))
if "non-affine" not in dead_run.stderr:
    fail(dead_run.stderr)

both = write_graph(
    "bilinear",
    [("a", "0", "10", "1"), ("b", "0", "10", "1")],
    [
        ("prod", MUL(P("a"), P("b"))),
        ("flag", WHEN(CMP(">", {"op": "ref", "node": "prod"}, C(0)), SYM("yes"), SYM("no"))),
    ],
)
rows = labeled([({"a": "1", "b": "1"}, {"flag": "yes"})])
bilinear = run(
    [
        "tune", both, "--input", rows, "--direction", "a=1,b=1",
        "--output", "flag", "--positive", "yes",
    ],
    expect=(1,),
)
if "non-affine" not in bilinear.stderr:
    fail(bilinear.stderr)
affine = run(
    [
        "tune", both, "--input", rows, "--direction", "a=1", "--origin", "b=1",
        "--output", "flag", "--positive", "yes", "--json",
    ]
)
if json.loads(affine.stdout).get("best") is None:
    fail("a line that sweeps only one factor of a product should stay affine")

big = str(2**100)
overflow = write_graph(
    "overflow",
    [],
    [("prod", MUL(C(big), C(big)))],
)
over = run(["eval", overflow, "--output", "prod"], expect=(1,))
if "i128" not in over.stderr:
    fail(over.stderr)

eq = write_graph(
    "equality-locus",
    [("x", "0", "100", "0"), ("y", "0", "100", "0")],
    [("v", WHEN(CMP("==", P("x"), C(50)), SYM("pos"), SYM("neg")))],
)
atlas2d = json.loads(
    run(
        [
            "atlas2d", eq, "--axis-x", "x", "--axis-y", "y",
            "--min-x", "0", "--max-x", "100", "--min-y", "0", "--max-y", "100",
            "--output", "v", "--json",
        ]
    ).stdout
)
disagreed = False
for regime in atlas2d["regimes"]:
    witness = regime["witness"]
    at = regime["outputs"]["v"]["at_witness"]
    point = json.loads(
        run(
            [
                "eval", eq,
                "--param", f"x={witness['x']}",
                "--param", f"y={witness['y']}",
                "--output", "v", "--json",
            ]
        ).stdout
    )
    if at.get("sym") != point["outputs"]["v"].get("sym"):
        disagreed = at.get("sym") == "neg" and point["outputs"]["v"].get("sym") == "pos"
        if disagreed:
            break
if not disagreed:
    fail("expected a 2D equality-locus witness that atlas2d calls neg and eval calls pos")

threshold = write_graph(
    "threshold",
    [("score", "0", "100", "0"), ("cutoff", "0", "100", "50")],
    [("verdict", WHEN(CMP(">=", P("score"), P("cutoff")), SYM("pos"), SYM("neg")))],
)
train = labeled(
    [
        ({"score": "10"}, {"verdict": "pos"}),
        ({"score": "20"}, {"verdict": "pos"}),
        ({"score": "80"}, {"verdict": "neg"}),
        ({"score": "90"}, {"verdict": "neg"}),
        ({"score": "70"}, {"verdict": "neg"}),
    ]
)
held_rows = [
    ({"score": "15"}, {"verdict": "pos"}),
    ({"score": "85"}, {"verdict": "neg"}),
]
held = labeled(held_rows)
negative = run(
    [
        "tune", threshold, "--input", train, "--param", "cutoff",
        "--output", "verdict", "--positive", "pos", "--min-margin", "-1",
    ],
    expect=(1,),
)
if "min_margin must be non-negative" not in negative.stderr:
    fail(negative.stderr)
floor = run(
    [
        "tune", threshold, "--input", train, "--param", "cutoff",
        "--output", "verdict", "--positive", "pos", "--min-margin", "1",
    ],
    expect=(2,),
)
if json.loads(run(
    [
        "tune", threshold, "--input", train, "--param", "cutoff",
        "--output", "verdict", "--positive", "pos", "--min-margin", "1", "--json",
    ],
    expect=(2,),
).stdout)["best"] is not None:
    fail("an impossible margin floor still reported an optimum")
tuned = json.loads(
    run(
        [
            "tune", threshold, "--input", train, "--param", "cutoff",
            "--output", "verdict", "--positive", "pos", "--held-out", held, "--json",
        ]
    ).stdout
)
witness = tuned["best"]["witness"]
held_counts = {k: tuned["held_out"][k] for k in ("tp", "fp", "tn", "fn")}
pinned = tmp / "held-at-witness.jsonl"
pinned_lines = []
for i, (params, expected) in enumerate(held_rows, start=1):
    params = dict(params)
    params["cutoff"] = witness
    pinned_lines.append(
        json.dumps(
            {
                "id": f"h{i}",
                "params": {k: str(v) for k, v in params.items()},
                "expected": expected,
            }
        )
    )
pinned.write_text("\n".join(pinned_lines) + "\n", encoding="utf-8")
cal = json.loads(
    run(
        [
            "calibrate", threshold, "--input", str(pinned),
            "--output", "verdict", "--positive", "pos", "--json",
        ]
    ).stdout
)
binary = cal["primary"]["binary"]
for key in ("tp", "fp", "tn", "fn"):
    if held_counts[key] != binary[key]:
        fail(f"held-out {key}={held_counts[key]} but calibrate at the witness has {binary[key]}")

folded = json.loads(
    run(
        [
            "tune", threshold, "--input", train, "--param", "cutoff",
            "--output", "verdict", "--positive", "pos", "--folds", "3", "--json",
        ]
    ).stdout
)
counts = [fold["val_records"] for fold in folded["kfold"]["folds"]]
if counts != [2, 2, 1]:
    fail(f"k=3 on 5 records should validate 2,2,1 in corpus order, got {counts}")
if not isinstance(folded["kfold"]["consensus"]["empty"], bool):
    fail("k-fold consensus.empty is missing")

plane = write_graph(
    "plane",
    [("signal", "0", "10", "0"), ("cut", "0", "10", "5"), ("weight", "0", "10", "5")],
    [
        ("blend", MUL(P("weight"), P("signal"))),
        ("verdict", WHEN(CMP(">=", {"op": "ref", "node": "blend"}, P("cut")), SYM("pos"), SYM("neg"))),
    ],
)
plane_rows = labeled(
    [
        ({"signal": "1"}, {"verdict": "neg"}),
        ({"signal": "3"}, {"verdict": "neg"}),
        ({"signal": "8"}, {"verdict": "pos"}),
        ({"signal": "9"}, {"verdict": "pos"}),
    ]
)
tuned2d = json.loads(
    run(
        [
            "tune2d", plane, "--input", plane_rows,
            "--param-x", "cut", "--param-y", "weight",
            "--output", "verdict", "--positive", "pos", "--json",
        ]
    ).stdout
)
if tuned2d["regions_count"] > tuned2d["cells_count"]:
    fail("regions outnumber cells")
region = tuned2d["best_region"]
if region is None or "margin" not in region or "x" not in region["witness"]:
    fail(f"tune2d did not report a max-margin region witness: {region}")
merged2d = json.loads(
    run(
        [
            "tune2d",
            str(root / "fixtures" / "brand-impersonation.json"),
            "--input",
            str(root / "fixtures" / "brand-impersonation-labeled.jsonl"),
            "--param-x", "login_form_score",
            "--param-y", "domain_age_days",
            "--output", "verdict",
            "--positive", "impersonation",
            "--json",
        ]
    ).stdout
)
if merged2d["regions_count"] >= merged2d["cells_count"] or merged2d["counters"]["phantom_edges"] <= 0:
    fail(
        f"expected phantom edges to merge cells into fewer regions, got "
        f"cells={merged2d['cells_count']} regions={merged2d['regions_count']} "
        f"phantom_edges={merged2d['counters']['phantom_edges']}"
    )

def answer_graph(order):
    conds = [
        CMP("<", P("x"), C(5)),
        CMP(">", P("y"), C(0)),
    ]
    if order == "yx":
        conds.reverse()
    return write_graph(
        f"order-{order}",
        [("x", "0", "20", "0"), ("y", "0", "20", "0")],
        [("answer", WHEN(AND(conds), SYM("yes"), SYM("no")))],
    )


for order in ("xy", "yx"):
    graph = answer_graph(order)
    for window in (None, ("0", "20"), ("6", "8")):
        args = ["eval", graph, "--param", "x=7", "--param", "y=missing", "--output", "answer", "--json"]
        if window:
            args[2:2] = ["--axis", "x", "--min", window[0], "--max", window[1]]
        point = json.loads(run(args).stdout)
        if sym_of(point, "answer") != "no":
            fail(f"and/or order {order} window {window} did not settle to no")

changer = WHEN(CMP("<", P("x"), C(5)), C(0), C(0), label="p")
keeper = ADD(
    WHEN(CMP("<", P("x"), C(5)), C(0), C(0), label="p"),
    WHEN(CMP(">=", P("x"), C(5)), C(0), C(0), label="p"),
)
joint = write_graph(
    "union-branches",
    [("x", "0", "10", "0")],
    [("changer", changer), ("keeper", keeper)],
)
alone = write_graph(
    "changer-alone",
    [("x", "0", "10", "0")],
    [("changer", changer)],
)
joint_atlas = json.loads(
    run(
        ["atlas", joint, "--axis", "x", "--min", "0", "--max", "10", "--output", "changer", "--output", "keeper", "--json"]
    ).stdout
)
quiet = [
    b for b in joint_atlas["boundaries"]
    if b["kind"] == "rule_change" and b["activated_branches"] == [] and b["deactivated_branches"] == []
]
if not quiet:
    fail(f"joint atlas did not report a rule change with an empty branch diff: {joint_atlas['boundaries']}")
alone_atlas = json.loads(
    run(["atlas", alone, "--axis", "x", "--min", "0", "--max", "10", "--output", "changer", "--json"]).stdout
)
if not any(b["activated_branches"] or b["deactivated_branches"] for b in alone_atlas["boundaries"]):
    fail("changer alone should show its own branch change")

chains = write_graph(
    "bare-names",
    [("x", "0", "10", "0")],
    [
        (
            "left",
            {
                "op": "first_match",
                "cases": [
                    {"name": "hit", "cond": CMP("<", P("x"), C(5)), "then": SYM("left")},
                ],
                "default": SYM("other"),
            },
        ),
        (
            "right",
            {
                "op": "first_match",
                "cases": [
                    {"name": "hit", "cond": CMP("<", P("x"), C(5)), "then": SYM("right")},
                ],
                "default": SYM("other"),
            },
        ),
    ],
)
named = json.loads(
    run(["eval", chains, "--param", "x=1", "--output", "left", "--output", "right", "--json"]).stdout
)
if sym_of(named, "left") == sym_of(named, "right"):
    fail("the two unlabelled chains should differ in symbol")
if named["active_branches"] != ["hit"]:
    fail(f"reused bare case names collapsed incorrectly: {named['active_branches']}")

brackets = write_graph(
    "brackets-zero",
    [("x", "0", "30", "0")],
    [
        (
            "tax",
            {
                "op": "brackets",
                "label": "slab",
                "input": P("x"),
                "tiers": [{"up_to": "10", "rate": "1"}, {"rate": "2"}],
            },
        )
    ],
)
at_zero = json.loads(run(["eval", brackets, "--param", "x=0", "--output", "tax", "--json"]).stdout)
if "slab:zero" not in at_zero["active_branches"]:
    fail(f"eval at zero did not report slab:zero: {at_zero['active_branches']}")
bracket_atlas = json.loads(
    run(["atlas", brackets, "--axis", "x", "--min", "0", "--max", "30", "--output", "tax", "--json"]).stdout
)
held_regime = None
for regime in bracket_atlas["regimes"]:
    if contains(regime["interval"], "0") and "slab:tier_1" in regime["active_branches"]:
        held_regime = regime
        break
if held_regime is None or "slab:zero" in held_regime["active_branches"]:
    fail("the regime that holds zero should report the first tier, not the zero branch")

descent = run(
    [
        "descent",
        str(root / "fixtures" / "multi-signal-scoring.json"),
        "--input",
        str(root / "fixtures" / "multi-signal-scoring-labeled.jsonl"),
        "--params", "weight_a,weight_b,weight_c,alert_threshold",
        "--directions", "coordinate",
        "--seed", "1",
        "--restarts", "1",
        "--max-iters", "2",
        "--output", "verdict",
        "--positive", "alert",
        "--json",
    ],
    expect=(0, 2),
)
report = json.loads(descent.stdout)
if report.get("scope_label") != SCOPE:
    fail(f"descent scope label drifted: {report.get('scope_label')}")

for fixture in (root / "fixtures").rglob("*"):
    if not fixture.is_file():
        continue
    text = fixture.read_text(encoding="utf-8", errors="replace")
    if any(p in text for p in PRIVATE_PATHS) or EMAIL_RE.search(text):
        fail(f"synthetic fixture contains a private path or email: {fixture}")

wf_dir = root / ".github" / "workflows"
for workflow in sorted(wf_dir.glob("*.yml")) + sorted(wf_dir.glob("*.yaml")):
    text = workflow.read_text(encoding="utf-8").lower()
    if "cargo publish" in text or "pypi" in text or "crates.io" in text:
        fail(f"{workflow} publishes a package")

# --- README commands, as written, except the gate this script is already inside ---
ci_line_seen = False
html_out = root / "tune-weight.html"
html_preexisted = html_out.exists()
blocks = re.findall(r"```sh\n(.*?)```", readme, re.S)
commands = []
for block in blocks:
    buf = ""
    for line in block.splitlines():
        stripped = line.strip()
        if not buf and stripped.startswith("#"):
            continue
        if line.rstrip().endswith("\\"):
            buf += line.rstrip()[:-1].rstrip() + " "
        else:
            buf += stripped
            if buf.strip():
                commands.append(buf.strip())
            buf = ""
    if buf.strip():
        commands.append(buf.strip())
if not commands:
    fail("README.md has no shell commands")
for command in commands:
    if command == "sh hack/ci.sh":
        ci_line_seen = True
        continue
    argv = shlex.split(command)
    if argv and argv[0] == "cargo":
        argv[0] = cargo
    proc = subprocess.run(argv, cwd=root, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        fail(f"README command failed: {command}\nstdout:\n{proc.stdout}\nstderr:\n{proc.stderr}")
    if command.startswith("cargo run") and " explain " in f" {command} ":
        if "Decision:" not in proc.stdout or "verdict" not in proc.stdout:
            fail(f"explain sample drifted:\n{proc.stdout}")
    if " tune " in f" {command} ":
        if (
            "OPTIMAL INTERVAL" not in proc.stdout
            or "16300/231" not in proc.stdout
            or "margin 14.72% (34/231)" not in proc.stdout
        ):
            fail(f"tune sample drifted:\n{proc.stdout}")
        if "--html" in argv and "tune-weight.html" in argv:
            if not html_out.is_file() or html_out.stat().st_size == 0:
                fail("README tune --html command did not write non-empty tune-weight.html")
    if " atlas " in f" {command} " and not proc.stdout.strip():
        fail("atlas README command produced no output")
if not html_preexisted and html_out.exists():
    html_out.unlink()
if not ci_line_seen:
    fail("README.md no longer shows sh hack/ci.sh")
ci_script = (root / "hack" / "ci.sh").read_text(encoding="utf-8")
workflow = (root / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
if not ci_script.startswith("#!/bin/sh") or "sh hack/ci.sh" not in workflow:
    fail("sh hack/ci.sh is not the delegated gate")
go_blocks = re.findall(r"```go\n(.*?)```", readme, re.S)
if not go_blocks:
    fail("README.md Go sample is missing")
for block in go_blocks:
    if "float64" in block or "float32" in block:
        fail("README Go sample constructs a float")

print("[m11] PASS")
PY
