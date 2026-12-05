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
"$BILBIN" verify spec/bil/kernel.bil --prover "$PROVER" --allow-bounded >"$OUT"
PROVED="$(grep -c '^  \[PROVED' "$OUT" || true)"
BOUNDED="$(grep -c '^  \[BOUNDED' "$OUT" || true)"
OTHER="$(grep -c '^  \[\(UNKNOWN\|REFUTED\)' "$OUT" || true)"
echo "  proved: $PROVED  bounded: $BOUNDED  other: $OTHER"
if [ "$OTHER" -ne 0 ]; then
  grep '^  \[\(UNKNOWN\|REFUTED\)' "$OUT" >&2
  echo "FAIL: bil verify left obligations neither proved nor bounded" >&2
  exit 1
fi

echo "==> [bil] run spec/bil/vectors.bil (differential vectors from the Rust implementation)"
"$BILBIN" run spec/bil/vectors.bil
echo "bil: ok"
