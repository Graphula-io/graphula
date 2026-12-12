#!/bin/sh
# GRAPHULA-SKELETON
# M10.1 cited-pack checks run below and must pass. The non-zero exit is the
# still-open M10.3 fixed-grid comparison. M10.2 stays blocked on an external
# graphula.witness/v1 runner. M10.skeleton stays true until M10.3 is done.
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
echo "[m10] M10.1 cited reference pack"
"$CARGO" build -p graphula-cli --quiet
BIN="$TARGET_DIR/debug/graphula"
python3 -I -B "$ROOT/hack/acceptance/m10_1_check.py" "$ROOT" "$BIN"

echo "[m10] M10.1 checks passed"
echo "M10.3 fixed-grid comparison is not implemented (M10.2 remains blocked on an external graphula.witness/v1 runner)" >&2
exit 1
