#!/bin/sh
# Long run of the differential harness (docs/design/m6-randomized-differential-harness.md).
#
# Runs every differential test in the release profile at a case count above the gate's.
# GRAPHULA_SOAK_CASES sets the count for the sweep tests. The tuning tests run a tenth of it,
# because each tuning case evaluates a whole corpus at every drawn point.
# GRAPHULA_CHECK_SEED, if set, moves the first seed, so repeated soaks cover new cases.
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

CASES="${GRAPHULA_SOAK_CASES:-5000}"
TUNE_CASES=$((CASES / 10))
[ "$TUNE_CASES" -ge 1 ] || TUNE_CASES=1

LOG="$(mktemp)"
trap 'rm -f "$LOG"' EXIT
trap 'exit 130' INT TERM

run() {
  # $1 = case count; the rest = test targets. The log is shown in full on failure.
  count="$1"
  shift
  if ! GRAPHULA_CHECK_CASES="$count" "$CARGO" test --release -p graphula-core "$@" -- --nocapture >"$LOG" 2>&1; then
    cat "$LOG" >&2
    echo "FAIL: soak run failed (cases=$count, targets: $*)" >&2
    exit 1
  fi
  # Not anchored at the start of a line: with one test thread the harness prints
  # "test <name> ... " first and a test's first line of output follows on the same line.
  grep -E '(differential_(1d|2d|tune|tune2d)|condition_order (1D|2D)): [0-9]' "$LOG" || true
}

echo "==> [soak] sweeps: $CASES cases each, release profile"
run "$CASES" --test differential_1d --test differential_2d --test condition_order

echo "==> [soak] tuning: $TUNE_CASES cases each, release profile"
run "$TUNE_CASES" --test differential_tune --test differential_tune2d

echo "==> [soak] GREEN"
