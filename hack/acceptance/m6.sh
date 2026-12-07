#!/bin/sh
# M6 acceptance: the randomized differential harness
# (docs/design/m6-randomized-differential-harness.md).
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
unset GRAPHULA_CHECK_SEED GRAPHULA_CHECK_CASES GRAPHULA_CHECK_MUTANT GRAPHULA_SOAK_CASES

TMPDIR_M6="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_M6"' EXIT
# Some shells run the EXIT trap on a signal and some do not. Exiting from the signal runs it.
trap 'exit 130' INT TERM

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# Runs a command that must succeed, keeping its output. Shows the output if it fails.
must_pass() {
  log="$1"
  shift
  if ! "$@" >"$log" 2>&1; then
    cat "$log" >&2
    fail "expected success: $*"
  fi
}

# Runs a command that must fail, keeping its output. Shows the output if it succeeds.
must_fail() {
  log="$1"
  shift
  if "$@" >"$log" 2>&1; then
    cat "$log" >&2
    fail "expected failure: $*"
  fi
}

echo "[m6] 1. fixed-seed run of every differential test"
FIXED="$TMPDIR_M6/fixed.log"
must_pass "$FIXED" "$CARGO" test -p graphula-core \
  --test condition_agreement --test condition_order --test differential_1d --test differential_2d \
  --test differential_tune --test differential_tune2d -- --nocapture
# No pattern below is anchored at the start of a line: with one test thread the test harness
# prints "test <name> ... " first and a test's first line of output follows on the same line.
grep -E 'differential_(1d|2d|tune|tune2d): [0-9]' "$FIXED"
grep -q 'condition_order 1D: [0-9]' "$FIXED" || fail "the 1D order properties printed no totals"
grep -q 'condition_order 2D: [0-9]' "$FIXED" || fail "the 2D order properties printed no totals"
grep -E 'condition_order (1D|2D): [0-9]' "$FIXED"

echo "[m6] 2. every expression operator and condition predicate of the specification is drawn"
python3 -I -B - "$FIXED" <<'PY'
import re, sys

expected = {
    "const", "param", "sym", "tags", "ref", "add", "sub", "scale", "mul", "min", "max", "clamp",
    "tag_if", "set_union", "set_diff", "when", "first_match", "brackets", "linear_phaseout",
    "unresolved", "outside_scope",
    "cmp", "sym_eq", "sym_in", "has_tag", "circumstance_eq", "circumstance_in", "param_missing",
    "and", "or", "not",
}
for test in ("differential_1d", "differential_2d"):
    counts = {}
    for line in open(sys.argv[1], encoding="utf-8"):
        m = re.search(rf"{test}: operator (\S+)\s+(\d+)\s*$", line)
        if m:
            counts[m.group(1)] = int(m.group(2))
    missing = sorted(expected - set(counts))
    extra = sorted(set(counts) - expected)
    zero = sorted(k for k, v in counts.items() if v == 0)
    assert not missing, f"{test}: never drawn: {missing}"
    assert not extra, f"{test}: not in the specification's tables: {extra}"
    assert not zero, f"{test}: drawn zero times: {zero}"
    print(f"[m6]    {test}: {len(counts)} operators and predicates, fewest draws {min(counts.values())}")
    print("[m6]      " + " ".join(f"{k}={v}" for k, v in sorted(counts.items())))
PY

echo "[m6] 3. a wrong reference is caught, and its failure is reproduced from the seed it printed"
SEED="$(sed -n 's/.*differential_1d: mutant reference caught at case [0-9]* (seed \([0-9]*\)).*/\1/p' "$FIXED")"
[ -n "$SEED" ] || fail "the mutant reference was not reported as caught"
REPRO="$TMPDIR_M6/repro.log"
must_fail "$REPRO" env GRAPHULA_CHECK_MUTANT=1 GRAPHULA_CHECK_SEED="$SEED" GRAPHULA_CHECK_CASES=1 \
  "$CARGO" test -p graphula-core --test differential_1d regimes_agree
grep -q "property P3 failed for seed $SEED" "$REPRO" \
  || { cat "$REPRO" >&2; fail "seed $SEED did not reproduce the P3 failure of the wrong reference"; }
# The same seed passes against the true reference, so the failure above is the mutant's.
must_pass "$TMPDIR_M6/repro-true.log" env GRAPHULA_CHECK_SEED="$SEED" GRAPHULA_CHECK_CASES=1 \
  "$CARGO" test -p graphula-core --test differential_1d regimes_agree
echo "[m6]    seed $SEED fails P3 against the wrong reference and passes against the true one"

echo "[m6] 4. the tests of and/or and the seeds pinned for finding R12 fail against the v0.1.0 sources"
GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git rev-parse -q --verify 'refs/tags/v0.1.0^{commit}' >/dev/null \
  || fail "tag v0.1.0 is not present; fetch tags from the upstream repository before running this gate"
OLD="$TMPDIR_M6/v0.1.0"
mkdir "$OLD"
GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git archive v0.1.0 | tar -x -C "$OLD"
[ -f "$OLD/Cargo.toml" ] || fail "could not export the sources of the tag v0.1.0"
[ ! -e "$OLD/crates/graphula-core/tests" ] || fail "v0.1.0 is expected to have no integration tests"
cp -R crates/graphula-core/tests "$OLD/crates/graphula-core/tests"

old_test() {
  # $1 = log; $2 = case count, or "default"; the rest = cargo test arguments, run inside the
  # v0.1.0 tree. A count of 0 runs the pinned seeds alone.
  log="$1"
  count="$2"
  shift 2
  if [ "$count" = default ]; then
    ( cd "$OLD" && "$CARGO" test -p graphula-core "$@" ) >"$log" 2>&1
  else
    ( cd "$OLD" && env GRAPHULA_CHECK_CASES="$count" "$CARGO" test -p graphula-core "$@" ) >"$log" 2>&1
  fi
}

if old_test "$TMPDIR_M6/old-agreement.log" default --test condition_agreement; then
  cat "$TMPDIR_M6/old-agreement.log" >&2
  fail "the hand-written tests of and/or pass against v0.1.0"
fi
# Two of the eighteen state what v0.1.0 did as well: a condition that no operand settles cites every
# operand, and operands beside a guard that settles nothing cut the sweep. Those two must pass
# there and the other sixteen must fail.
grep -q 'test result: FAILED. 2 passed; 16 failed' "$TMPDIR_M6/old-agreement.log" \
  || { cat "$TMPDIR_M6/old-agreement.log" >&2; fail "expected sixteen of the eighteen hand-written tests of and/or to fail against v0.1.0"; }
for control in a_condition_that_no_operand_settles_cites_every_operand \
  without_the_guard_the_same_operands_cut_the_sweep; do
  grep -q "test $control \.\.\. ok" "$TMPDIR_M6/old-agreement.log" \
    || { cat "$TMPDIR_M6/old-agreement.log" >&2; fail "expected $control to pass against v0.1.0"; }
done
echo "[m6]    condition_agreement: 16 of 18 fail against v0.1.0, and the two that state what it also did pass"

# O1 and O4 each compare two sweeps of the regime engine. The regime engine of v0.1.0 depended on
# the order of the operands of and/or, so both must fail there: O1 over one parameter, O4 over two.
if old_test "$TMPDIR_M6/old-order.log" default --test condition_order; then
  cat "$TMPDIR_M6/old-order.log" >&2
  fail "the order properties pass against v0.1.0"
fi
for property in O1 O4; do
  grep -q "property $property failed for seed" "$TMPDIR_M6/old-order.log" \
    || { cat "$TMPDIR_M6/old-order.log" >&2; fail "expected $property to fail against v0.1.0"; }
done
echo "[m6]    condition_order: O1 and O4 fail against v0.1.0"

for pair in differential_1d:P3 differential_2d:P7 differential_tune:P10; do
  target="${pair%%:*}"
  property="${pair##*:}"
  log="$TMPDIR_M6/old-$target.log"
  if old_test "$log" 0 --test "$target"; then
    cat "$log" >&2
    fail "the pinned seed of $target passes against v0.1.0"
  fi
  grep -q "property $property failed for pinned seed" "$log" \
    || { cat "$log" >&2; fail "expected the pinned seed of $target to fail $property against v0.1.0"; }
  echo "[m6]    $target: the pinned seed fails $property against v0.1.0"
done

echo "[m6] 5. soak run at the case count hack/soak.sh fixes"
sh hack/soak.sh

echo "[m6] PASS"
