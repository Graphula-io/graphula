#!/bin/sh
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
cd "$ROOT"

echo "==> [viz] 1. build release wasm32 binary (graphula-ffi)"
cargo build --release -p graphula-ffi --target wasm32-unknown-unknown

echo "==> [viz] 2. build release CLI (graphula-cli)"
cargo build --release -p graphula-cli

mkdir -p viz/assets/fixtures viz/exports
cp target/wasm32-unknown-unknown/release/graphula_ffi.wasm viz/assets/graphula_ffi.wasm
cp fixtures/*.json fixtures/*.jsonl viz/assets/fixtures/

CLI="./target/release/graphula"

echo "==> [viz] 3. export standalone zero-CDN 3D HTML scenes"
"$CLI" export-html fixtures/us-tax-2024.json \
  --axis-x salary --min-x 0 --max-x 250000 \
  --axis-y pretax_401k --min-y 0 --max-y 23000 \
  -c filing_status=single -c qualifying_children=0 \
  --output total_tax --output net_cash --output savers_credit_cliff \
  --maximize net_cash \
  --3d --z-output total_tax \
  --out viz/exports/tax-cliff-3d.html

"$CLI" tune2d fixtures/brand-impersonation.json \
  --input fixtures/brand-impersonation-labeled.jsonl \
  --param-x impersonation_threshold --param-y visual_weight \
  --output verdict --positive impersonation \
  --html-3d viz/exports/tune2d-plateau-3d.html \
  --json >/dev/null

"$CLI" export-html fixtures/derived-categorization.json \
  --axis-x anomaly_score --min-x 0 --max-x 100 \
  --axis-y trust_score --min-y 0 --max-y 100 \
  --output composite_risk --output verdict \
  --flip-at-x 75 --flip-at-y 20 --weight-x 2 --weight-y 1 --step 1 \
  --target "verdict==allow" \
  --3d --z-output composite_risk \
  --out viz/exports/categorization-flip-3d.html

echo "==> [viz] READY: serve repo root (e.g. python3 -m http.server -d viz 8080)"
ls -lh viz/assets/graphula_ffi.wasm viz/exports/*.html
