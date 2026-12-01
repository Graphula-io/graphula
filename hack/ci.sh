#!/bin/sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

echo "==> [ci] 1. workflow hygiene (hosted CI must delegate to local hack/ci.sh)"
if [ -d ".github/workflows" ]; then
  if [ ! -f ".github/workflows/ci.yml" ] || ! grep -q "sh hack/ci.sh" ".github/workflows/ci.yml"; then
    echo "FAIL: .github/workflows/ci.yml must delegate to sh hack/ci.sh (single gate of record)" >&2
    exit 1
  fi
fi

echo "==> [ci] 2. cargo fmt --check"
"$CARGO" fmt --all -- --check

echo "==> [ci] 3. cargo test --workspace"
"$CARGO" test --workspace

echo "==> [ci] 4. acceptance manifest dispatch and skeleton honesty"
python3 - "$ROOT" <<'PY'
import json, os, re, subprocess, sys

root = sys.argv[1]
manifest_path = os.path.join(root, "hack", "acceptance", "phases.json")
phases_md_path = os.path.join(root, "docs", "PHASES.md")

with open(manifest_path, "r", encoding="utf-8") as f:
    manifest = json.load(f)
with open(phases_md_path, "r", encoding="utf-8") as f:
    phases_md = f.read()

ledger_ids = set(re.findall(r"^\s*-\s+id:\s+(M[0-9]+)\b", phases_md, re.MULTILINE))
rows = {k: v for k, v in manifest.items() if not k.startswith("_")}
assert rows, "phases.json has no milestone rows"

for mid, row in rows.items():
    assert mid in ledger_ids, f"manifest row {mid} missing from docs/PHASES.md ({sorted(ledger_ids)})"
    gate = row["gate"]
    gate_abs = os.path.join(root, gate)
    assert os.path.isfile(gate_abs), f"gate script missing: {gate}"
    manual = bool(row.get("manual", False))
    skeleton = bool(row.get("skeleton", False))
    args = row.get("args", [])

    if manual:
        print(f"  [{mid}] manual gate ({gate}) -> pending manual run (not auto-greened)")
        continue

    if skeleton:
        with open(gate_abs, "r", encoding="utf-8") as gf:
            content = gf.read()
        assert "GRAPHULA-SKELETON" in content, f"skeleton gate {gate} missing GRAPHULA-SKELETON sentinel"
        res = subprocess.run(["sh", gate_abs] + args, cwd=root, capture_output=True, text=True)
        assert res.returncode != 0, f"FAIL: skeleton gate {mid} ({gate}) exited 0; skeletons must stay unmet"
        print(f"  [{mid}] skeleton gate ({gate}) -> honestly unmet (exit {res.returncode})")
    else:
        print(f"  [{mid}] running completed gate ({gate})...")
        res = subprocess.run(["sh", gate_abs] + args, cwd=root)
        if res.returncode != 0:
            sys.exit(res.returncode)
        print(f"  [{mid}] PASS ({gate})")
PY

echo "==> [ci] 5. DCO sign-off check"
if GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git rev-parse --verify HEAD >/dev/null 2>&1; then
  BAD_COMMITS=""
  for sha in $(GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git rev-list HEAD); do
    if ! GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git show -s --format=%B "$sha" | grep -q '^Signed-off-by: '; then
      BAD_COMMITS="$BAD_COMMITS $sha"
    fi
  done
  if [ -n "$BAD_COMMITS" ]; then
    echo "FAIL: commits missing DCO Signed-off-by trailer:$BAD_COMMITS" >&2
    exit 1
  fi
  echo "  all commits carry Signed-off-by trailer"
else
  echo "  no commits yet; skipping commit-history DCO check"
fi

echo "==> [ci] GREEN"
