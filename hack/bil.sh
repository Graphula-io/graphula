#!/bin/sh
# Optional: check, verify and run the bil reference model of the math kernel.
# bil is not a dependency of graphula. With no binary this prints "bil: skipped".
#   BIL=/path/to/bil sh hack/bil.sh       use a specific binary
#   BIL_PROVER=z3 sh hack/bil.sh          prover for `bil verify` (default: bil-smt)
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

BILBIN="${BIL:-}"
if [ -z "$BILBIN" ] && command -v bil >/dev/null 2>&1; then
  BILBIN="$(command -v bil)"
fi
if [ -z "$BILBIN" ] || [ ! -x "$BILBIN" ]; then
  echo "bil: skipped (no bil binary; set BIL or put bil on PATH)"
  exit 0
fi

PROVER="${BIL_PROVER:-bil-smt}"
OUT="$(mktemp "${TMPDIR:-/tmp}/graphula-bil.XXXXXX")"
trap 'rm -f "$OUT"' EXIT

echo "==> [bil] check spec/bil/kernel.bil"
"$BILBIN" check spec/bil/kernel.bil

echo "==> [bil] verify spec/bil/kernel.bil (prover: $PROVER, --allow-bounded)"
if ! "$BILBIN" verify spec/bil/kernel.bil --prover "$PROVER" --allow-bounded >"$OUT" 2>&1; then
  cat "$OUT" >&2
  echo "FAIL: bil verify exited non-zero" >&2
  exit 1
fi
# Fail closed: every status line must be PROVED or BOUNDED, at least one must be
# PROVED, and the count must match the obligation total bil reports in its header.
TOTAL="$(sed -n 's/^=== Formal Verification.*: \([0-9][0-9]*\) obligations ===$/\1/p' "$OUT")"
LINES="$(grep -cE '^ *\[[A-Z]' "$OUT" || true)"
PROVED="$(grep -cE '^  \[PROVED \(' "$OUT" || true)"
BOUNDED="$(grep -cE '^  \[BOUNDED \([0-9]+ samples\)\]' "$OUT" || true)"
echo "  obligations: ${TOTAL:-?}  proved: $PROVED  bounded: $BOUNDED  status lines: $LINES"
if [ -z "$TOTAL" ] || [ "$PROVED" -eq 0 ] || [ "$LINES" -ne "$TOTAL" ] ||
  [ "$((PROVED + BOUNDED))" -ne "$TOTAL" ]; then
  grep -E '^ *\[[A-Z]' "$OUT" | grep -vE '^  \[(PROVED \(|BOUNDED \([0-9]+ samples\)\])' >&2 || true
  echo "FAIL: bil verify did not prove or bound every obligation" >&2
  exit 1
fi

echo "==> [bil] run spec/bil/vectors.bil (differential vectors from the Rust implementation)"
"$BILBIN" run spec/bil/vectors.bil
echo "bil: ok"
