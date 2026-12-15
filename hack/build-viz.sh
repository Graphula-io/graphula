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

if command -v rustup >/dev/null 2>&1; then
  if ! rustup target list --installed 2>/dev/null | grep -qx "wasm32-unknown-unknown"; then
    echo "FAIL: wasm32-unknown-unknown target is not installed." >&2
    echo "Install it with: rustup target add wasm32-unknown-unknown" >&2
    exit 1
  fi
fi

echo "==> [viz] building graphula-ffi for wasm32-unknown-unknown (--release)"
"$CARGO" build -p graphula-ffi --target wasm32-unknown-unknown --release

WASM_SRC="${CARGO_TARGET_DIR:-$ROOT/target}/wasm32-unknown-unknown/release/graphula_ffi.wasm"
WASM_DST="$ROOT/viz/graphula_ffi.wasm"
if [ ! -f "$WASM_SRC" ]; then
  echo "FAIL: expected compiled WASM artifact at $WASM_SRC" >&2
  exit 1
fi
cp "$WASM_SRC" "$WASM_DST"

if command -v node >/dev/null 2>&1; then
  echo "==> [viz] checking JS syntax (node --check)"
  node --check "$ROOT/viz/presets.js"
  node --check "$ROOT/viz/studio.js"
fi

SIZE_BYTES="$(wc -c < "$WASM_DST" | tr -d ' ')"
echo "==> [viz] ready: $WASM_DST (${SIZE_BYTES} bytes)"
echo "    serve locally: python3 -m http.server 8765 --directory viz"
echo "    then open:     http://127.0.0.1:8765/"
