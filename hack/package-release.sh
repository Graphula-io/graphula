#!/bin/sh
# Build and package a self-contained Graphula release archive + SHA-256 checksums for the host target.
# Usage: sh hack/package-release.sh [version] [output-dir]
set -eu

ROOT="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

CARGO="${CARGO:-cargo}"
if ! command -v "$CARGO" >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
  CARGO="$HOME/.cargo/bin/cargo"
  PATH="$HOME/.cargo/bin:$PATH"
  export PATH
fi

RUSTC="${RUSTC:-rustc}"
WORKSPACE_VER="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
VERSION="${1:-$WORKSPACE_VER}"
OUT_DIR="${2:-$ROOT/target/release-dist}"
TARGET="${TARGET:-$("$RUSTC" -vV | sed -n 's/^host: //p')}"

[ -n "$VERSION" ] || { echo "FAIL: could not detect workspace version" >&2; exit 1; }
[ -n "$TARGET" ] || { echo "FAIL: could not detect host target triple" >&2; exit 1; }
if [ "$VERSION" != "$WORKSPACE_VER" ]; then
  echo "FAIL: requested release version '$VERSION' does not match Cargo.toml workspace version '$WORKSPACE_VER'" >&2
  exit 1
fi

if [ "${ALLOW_UNVERIFIED_TAG:-0}" != "1" ]; then
  if ! git rev-parse --verify HEAD >/dev/null 2>&1; then
    echo "FAIL: not in a git checkout (set ALLOW_UNVERIFIED_TAG=1 to bypass)" >&2
    exit 1
  fi
  if [ -n "$(git status --porcelain)" ]; then
    echo "FAIL: working tree is dirty; commit and tag v$VERSION before packaging" >&2
    exit 1
  fi
  TAG_REF="refs/tags/v${VERSION}"
  if ! TAG_COMMIT="$(git rev-parse --verify "${TAG_REF}^{commit}" 2>/dev/null)"; then
    echo "FAIL: tag v$VERSION does not exist (create annotated tag v$VERSION at HEAD first, or set ALLOW_UNVERIFIED_TAG=1 for a local dry run)" >&2
    exit 1
  fi
  HEAD_COMMIT="$(git rev-parse HEAD)"
  if [ "$HEAD_COMMIT" != "$TAG_COMMIT" ]; then
    echo "FAIL: HEAD ($HEAD_COMMIT) does not match tag v$VERSION ($TAG_COMMIT); refusing to package mismatched release" >&2
    exit 1
  fi
  echo "==> [release] verified clean tree at tag v$VERSION ($HEAD_COMMIT)"
fi

echo "==> [release] building graphula-cli and graphula-ffi for $TARGET (v$VERSION)"
"$CARGO" build --release --locked -p graphula-cli -p graphula-ffi

WASM_BUILT=0
if command -v rustup >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -qx "wasm32-unknown-unknown"; then
  echo "==> [release] building graphula_ffi.wasm (wasm32-unknown-unknown)"
  "$CARGO" build --release --locked -p graphula-ffi --target wasm32-unknown-unknown
  WASM_BUILT=1
fi

STAGE_NAME="graphula-v${VERSION}-${TARGET}"
STAGE_DIR="$OUT_DIR/$STAGE_NAME"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/bin" "$STAGE_DIR/lib" "$STAGE_DIR/include" "$STAGE_DIR/python"

case "$TARGET" in
  *windows*)
    cp "$ROOT/target/release/graphula.exe" "$STAGE_DIR/bin/"
    cp "$ROOT/target/release/graphula_ffi.dll" "$STAGE_DIR/lib/"
    ;;
  *apple-darwin*)
    cp "$ROOT/target/release/graphula" "$STAGE_DIR/bin/"
    cp "$ROOT/target/release/libgraphula_ffi.dylib" "$STAGE_DIR/lib/"
    [ -f "$ROOT/target/release/libgraphula_ffi.a" ] && cp "$ROOT/target/release/libgraphula_ffi.a" "$STAGE_DIR/lib/"
    ;;
  *)
    cp "$ROOT/target/release/graphula" "$STAGE_DIR/bin/"
    cp "$ROOT/target/release/libgraphula_ffi.so" "$STAGE_DIR/lib/"
    [ -f "$ROOT/target/release/libgraphula_ffi.a" ] && cp "$ROOT/target/release/libgraphula_ffi.a" "$STAGE_DIR/lib/"
    ;;
esac

cp "$ROOT/crates/graphula-ffi/include/graphula.h" "$STAGE_DIR/include/"
cp "$ROOT/bindings/python/graphula.py" "$STAGE_DIR/python/"
cp "$ROOT/LICENSE" "$ROOT/NOTICE" "$ROOT/README.md" "$STAGE_DIR/"

if [ "$WASM_BUILT" = "1" ] && [ -f "$ROOT/target/wasm32-unknown-unknown/release/graphula_ffi.wasm" ]; then
  mkdir -p "$STAGE_DIR/wasm"
  cp "$ROOT/target/wasm32-unknown-unknown/release/graphula_ffi.wasm" "$STAGE_DIR/wasm/"
fi

ARCHIVE="$OUT_DIR/${STAGE_NAME}.tar.gz"
rm -f "$ARCHIVE"
tar -C "$OUT_DIR" -czf "$ARCHIVE" "$STAGE_NAME"

if command -v shasum >/dev/null 2>&1; then
  (cd "$OUT_DIR" && shasum -a 256 "${STAGE_NAME}.tar.gz" > "${STAGE_NAME}.tar.gz.sha256")
elif command -v sha256sum >/dev/null 2>&1; then
  (cd "$OUT_DIR" && sha256sum "${STAGE_NAME}.tar.gz" > "${STAGE_NAME}.tar.gz.sha256")
else
  echo "FAIL: neither shasum nor sha256sum is installed" >&2
  exit 1
fi

rm -rf "$STAGE_DIR"
echo "==> [release] packaged $ARCHIVE"
cat "$OUT_DIR/${STAGE_NAME}.tar.gz.sha256"
