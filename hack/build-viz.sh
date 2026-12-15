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
  echo "==> [viz] checking JS syntax and live WASM studio smoke suite (node)"
  node --check "$ROOT/viz/presets.js"
  node --check "$ROOT/viz/studio.js"
  node - "$ROOT" <<'JS'
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const assert = require('assert');

const root = process.argv[2];
const wasmBytes = fs.readFileSync(path.join(root, 'viz', 'graphula_ffi.wasm'));
const presetsSrc = fs.readFileSync(path.join(root, 'viz', 'presets.js'), 'utf8');
const studioSrc = fs.readFileSync(path.join(root, 'viz', 'studio.js'), 'utf8');
const htmlSrc = fs.readFileSync(path.join(root, 'viz', 'index.html'), 'utf8');
const cssSrc = fs.readFileSync(path.join(root, 'viz', 'style.css'), 'utf8');

// 1. Zero-CDN invariant across all viz text assets
for (const [name, src] of [['index.html', htmlSrc], ['style.css', cssSrc], ['presets.js', presetsSrc], ['studio.js', studioSrc]]) {
  assert(!/https?:\/\//i.test(src), `unexpected URL in viz/${name}`);
}

// 2. Shader & outward normal guards in studio.js
assert(studioSrc.includes('const nx = -dz / nl, nz = dx / nl;'), 'studio.js must use outward (-dz, dx) wall normals');
assert(studioSrc.includes('float ndv = clamp(dot(n, v), 0.0, 1.0);'), 'studio.js must clamp dot(n, v) before pow()');

// 3. Load presets & studio helpers in isolated VM contexts
const presetsCtx = { window: {} };
vm.runInNewContext(presetsSrc, presetsCtx);
const presets = presetsCtx.window.GRAPHULA_PRESETS;
assert(Array.isArray(presets) && presets.length >= 4, 'expected >= 4 presets');

const studioMod = { exports: {} };
vm.runInNewContext(studioSrc, {
  window: { addEventListener() {}, GRAPHULA_PRESETS: presets },
  document: {},
  performance: { now: () => 0 },
  requestAnimationFrame() {},
  TextEncoder,
  TextDecoder,
  CSS: { escape: (s) => String(s) },
  module: studioMod,
});
const { formatOutcome, numericNodeIds, buildAtlas2DScene, buildTune2DScene, buildCadencePlan, state } = studioMod.exports;

// 4. Live WASM checks
const mod = new WebAssembly.Module(wasmBytes);
const inst = new WebAssembly.Instance(mod, {});
const ex = inst.exports;
const enc = new TextEncoder();
const dec = new TextDecoder();

function callWasm(fn, payload) {
  const bytes = enc.encode(typeof payload === 'string' ? payload : JSON.stringify(payload));
  const inPtr = ex.graphula_wasm_alloc(bytes.length) >>> 0;
  let packed;
  try {
    if (bytes.length > 0) new Uint8Array(ex.memory.buffer, inPtr, bytes.length).set(bytes);
    packed = ex[fn](inPtr, bytes.length);
  } finally {
    ex.graphula_wasm_free(inPtr, bytes.length);
  }
  const outPtr = Number((packed >> 32n) & 0xffffffffn) >>> 0;
  const outLen = Number(packed & 0xffffffffn) >>> 0;
  let str;
  try {
    str = dec.decode(new Uint8Array(ex.memory.buffer, outPtr, outLen));
  } finally {
    ex.graphula_wasm_free(outPtr, outLen);
  }
  return JSON.parse(str);
}

// 4a. Brand preset cand-20 must format as outsideScope(...) rather than raw JSON
const brand = presets.find((p) => p.key === 'brand');
const cand20 = brand.jsonl.trim().split('\n').map((l) => JSON.parse(l)).find((r) => r.id === 'cand-20');
assert(cand20, 'cand-20 missing from brand preset');
const ev20 = callWasm('graphula_wasm_eval', {
  graph: brand.graph,
  params: cand20.params || {},
  circumstances: cand20.circumstances || {},
  outputs: ['verdict'],
});
assert.strictEqual(ev20.ok, true);
const fmt20 = formatOutcome(ev20.outputs.verdict);
assert.strictEqual(fmt20.status, 'outsideScope', `got ${JSON.stringify(fmt20)}`);
assert(fmt20.text.startsWith('outsideScope('), `got ${fmt20.text}`);

// 4b. Every numeric node advertised by numericNodeIds() exports atlas2d_3d and optimizes with ok:true
for (const p of presets) {
  const nums = numericNodeIds(p.graph);
  assert(nums.length > 0, `preset ${p.key} expected numeric nodes`);
  for (const zid of nums) {
    const exp = callWasm('graphula_wasm_export_html', {
      mode: 'atlas2d_3d',
      graph: p.graph,
      axis_x: p.axisX,
      axis_y: p.axisY,
      z_output: zid,
      outputs: p.graph.nodes.map((n) => n.id),
    });
    assert.strictEqual(exp.ok, true, `preset ${p.key} z_output=${zid} failed: ${exp.error}`);
    const opt = callWasm('graphula_wasm_optimize2d', {
      graph: p.graph,
      axis_x: p.axisX,
      axis_y: p.axisY,
      objective: zid,
      direction: 'maximize',
      outputs: [zid],
    });
    assert.strictEqual(opt.ok, true, `preset ${p.key} optimize2d(${zid}) failed: ${opt.error}`);
  }
}

// 4c. Swapping tax axes without stale flipStart exports atlas2d_3d cleanly
const tax = presets.find((p) => p.key === 'tax');
const taxDefaults = Object.fromEntries(tax.graph.params.map((p) => [p.name, String(p.default)]));
const taxSwapFlip = callWasm('graphula_wasm_flip2d', {
  graph: tax.graph,
  axis_x: tax.axisY,
  axis_y: tax.axisX,
  at_x: taxDefaults[tax.axisY],
  at_y: taxDefaults[tax.axisX],
  targets: [tax.flipTarget],
  params: taxDefaults,
  outputs: ['total_tax', 'savers_credit_cliff'],
});
assert.strictEqual(taxSwapFlip.ok, true, `swapped tax flip2d failed: ${taxSwapFlip.error}`);
const taxSwapExp = callWasm('graphula_wasm_export_html', {
  mode: 'atlas2d_3d',
  graph: tax.graph,
  axis_x: tax.axisY,
  axis_y: tax.axisX,
  z_output: tax.zOutput,
  flip_at_x: taxDefaults[tax.axisY],
  flip_at_y: taxDefaults[tax.axisX],
  targets: [tax.flipTarget],
  params: taxDefaults,
  outputs: ['total_tax', 'savers_credit_cliff'],
});
assert.strictEqual(taxSwapExp.ok, true, `swapped tax export failed: ${taxSwapExp.error}`);

// 4d. Refusal regimes pin to flat floor 0.06 in buildAtlas2DScene without skewing numeric Z range
const mixGraph = {
  schema: 'graphula/v1',
  id: 'mix-refusal',
  title: 'Mix Refusal',
  params: [
    { name: 'x', min: '0', max: '100', default: '50' },
    { name: 'y', min: '0', max: '100', default: '50' },
  ],
  circumstances: [],
  nodes: [{
    id: 'z',
    expr: {
      op: 'when',
      cond: { op: 'cmp', cmp: '<', lhs: { op: 'param', name: 'x' }, rhs: { op: 'const', value: '50' } },
      then: { op: 'outside_scope', boundary: 'low x' },
      else: { op: 'add', lhs: { op: 'param', name: 'x' }, rhs: { op: 'const', value: '500' } },
    },
  }],
};
const mixAtlas = callWasm('graphula_wasm_atlas2d', {
  graph: mixGraph, axis_x: 'x', axis_y: 'y', outputs: ['z'],
});
assert.strictEqual(mixAtlas.ok, true);
state.zOutput = 'z';
state.axisX = 'x';
state.axisY = 'y';
state.params = { x: '50', y: '50' };
const mixScene = buildAtlas2DScene(mixAtlas, null, null);
const refCell = mixScene.cells.find((c) => c.role === 'refusal');
const numCell = mixScene.cells.find((c) => c.role === 'regime');
assert(refCell && numCell, 'expected both refusal and numeric regime cells');
assert(refCell.pts.every((pt) => pt[2] === 0.06), `refusal cell must stay at 0.06, got ${JSON.stringify(refCell.pts)}`);
assert(Math.min(...numCell.pts.map((pt) => pt[2])) <= 0.081, `numeric min Z skewed by refusal: ${JSON.stringify(numCell.pts)}`);

// 4e. buildTune2DScene deduplicates best + pareto_frontier when cells is empty (!cells_listed)
state.graph = brand.graph;
state.axisX = brand.axisX;
state.axisY = brand.axisY;
state.tuneObjective = 'f1';
const t2d = callWasm('graphula_wasm_tune2d', {
  graph: brand.graph,
  axis_x: brand.axisX,
  axis_y: brand.axisY,
  output: 'verdict',
  positive: 'impersonation',
  jsonl: brand.jsonl,
});
assert.strictEqual(t2d.ok, true);
const fakeUnlisted = Object.assign({}, t2d, { cells: [] });
const dedupScene = buildTune2DScene(fakeUnlisted);
const ids = dedupScene.cells.map((c) => c.id);
assert.strictEqual(new Set(ids).size, ids.length, `duplicate cells in unlisted tune2d scene: ${JSON.stringify(ids)}`);

// 4f. buildCadencePlan builds real shared walls, full dual-graph walk, and missed-cell count on brand tune2d
state.records = brand.jsonl.trim().split('\n').map((l) => JSON.parse(l));
state.cadenceMode = 'skip';
const fullTuneScene = buildTune2DScene(t2d);
const cadPlan = buildCadencePlan(fullTuneScene);
assert.strictEqual(cadPlan.nCells, 22, `expected 22 tune cells, got ${cadPlan.nCells}`);
assert.strictEqual(cadPlan.sharedWalls.length, 31, `expected 31 shared walls, got ${cadPlan.sharedWalls.length}`);
assert.strictEqual(cadPlan.walkSteps.length, 22, `expected 22 walk steps covering all cells, got ${cadPlan.walkSteps.length}`);
assert(cadPlan.missedCells.size > 0, 'page-skip stride should miss narrow brand tuning cells');

console.log('==> [viz] live WASM studio smoke suite PASS');
JS
fi

SIZE_BYTES="$(wc -c < "$WASM_DST" | tr -d ' ')"
echo "==> [viz] ready: $WASM_DST (${SIZE_BYTES} bytes)"
echo "    serve locally: python3 -m http.server 8765 --directory viz"
echo "    then open:     http://127.0.0.1:8765/"
