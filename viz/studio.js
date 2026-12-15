/* Graphula Atlas — Zero-CDN Live WebGL2 3D & Rule-Flow WASM Studio.
 * Talks directly to ./graphula_ffi.wasm using exact i128 rational strings.
 * Zero external network calls or CDN dependencies. */
(function () {
  'use strict';

  function esc(v) {
    return String(v).replace(/[&<>"']/g, (ch) => (
      { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[ch]
    ));
  }

  // Parse an exact rational string ("16300/231", "-42.5", "100") to a JS number
  // ONLY for canvas/WebGL display projection; exact strings are always preserved in UI text.
  function parseRat(raw) {
    if (raw === null || raw === undefined) return NaN;
    const s = String(raw).trim();
    if (!s) return NaN;
    const slash = s.indexOf('/');
    if (slash >= 0) {
      const n = Number(s.slice(0, slash));
      const d = Number(s.slice(slash + 1));
      return d === 0 ? NaN : n / d;
    }
    return Number(s);
  }

  function formatExactShort(raw) {
    if (raw === null || raw === undefined) return 'n/a';
    const s = String(raw);
    if (!s.includes('/')) return s;
    const v = parseRat(s);
    if (!Number.isFinite(v)) return s;
    return v.toFixed(2) + ' (' + s + ')';
  }

  function formatPctExact(raw) {
    const v = parseRat(raw);
    if (!Number.isFinite(v)) return 'n/a';
    return (v * 100).toFixed(1) + '%';
  }

  function formatOutcome(o) {
    if (!o) return { text: 'n/a', status: 'unknown', num: NaN };
    if (o.status === 'determined') {
      if (o.type === 'num') return { text: formatExactShort(o.value), status: 'determined', num: parseRat(o.value), raw: o.value };
      if (o.type === 'sym') return { text: String(o.sym), status: 'determined', num: NaN, raw: o.sym };
      if (o.type === 'set') return { text: '{' + (o.tags || []).join(', ') + '}', status: 'determined', num: NaN, raw: o.tags };
    }
    if (o.status === 'unresolved') return { text: 'unresolved(' + (o.missing || '?') + ')', status: 'unresolved', num: NaN };
    if (o.status === 'outsideScope' || o.status === 'outside_scope') {
      return { text: 'outsideScope(' + (o.boundary || '?') + ')', status: 'outsideScope', num: NaN };
    }
    return { text: JSON.stringify(o), status: 'unknown', num: NaN };
  }

  // --- WASM Linear-Memory Bridge ---
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  let wasmExports = null;

  async function initWasm() {
    const pill = document.getElementById('wasm-status');
    try {
      let result;
      if (WebAssembly.instantiateStreaming) {
        try {
          result = await WebAssembly.instantiateStreaming(fetch('./graphula_ffi.wasm'), {});
        } catch (_streamErr) {
          const resp = await fetch('./graphula_ffi.wasm');
          if (!resp.ok) throw new Error('HTTP ' + resp.status + ' loading ./graphula_ffi.wasm');
          const buf = await resp.arrayBuffer();
          result = await WebAssembly.instantiate(buf, {});
        }
      } else {
        const resp = await fetch('./graphula_ffi.wasm');
        if (!resp.ok) throw new Error('HTTP ' + resp.status + ' loading ./graphula_ffi.wasm');
        const buf = await resp.arrayBuffer();
        result = await WebAssembly.instantiate(buf, {});
      }
      wasmExports = result.instance.exports;
      pill.textContent = 'WASM LIVE · i128';
      pill.classList.add('ready');
      return true;
    } catch (err) {
      pill.textContent = 'Build WASM: sh hack/build-viz.sh';
      pill.classList.add('err');
      document.getElementById('hero-stats').textContent =
        'WASM artifact not found (' + err.message + '). Run `sh hack/build-viz.sh` and serve `viz/` over localhost.';
      return false;
    }
  }

  function callWasm(fnName, payload) {
    if (!wasmExports || typeof wasmExports[fnName] !== 'function') {
      return { ok: false, error: 'WASM export ' + fnName + ' unavailable' };
    }
    const text = typeof payload === 'string' ? payload : JSON.stringify(payload);
    const bytes = enc.encode(text);
    const inPtr = wasmExports.graphula_wasm_alloc(bytes.length) >>> 0;
    if (!inPtr && bytes.length > 0) {
      return { ok: false, error: 'WASM allocation failed' };
    }
    let packed;
    try {
      if (bytes.length > 0) {
        new Uint8Array(wasmExports.memory.buffer, inPtr, bytes.length).set(bytes);
      }
      packed = wasmExports[fnName](inPtr, bytes.length);
    } finally {
      wasmExports.graphula_wasm_free(inPtr, bytes.length);
    }

    const outPtr = Number((packed >> 32n) & 0xffffffffn) >>> 0;
    const outLen = Number(packed & 0xffffffffn) >>> 0;
    let outStr;
    try {
      const outBytes = new Uint8Array(wasmExports.memory.buffer, outPtr, outLen);
      outStr = dec.decode(outBytes);
    } finally {
      wasmExports.graphula_wasm_free(outPtr, outLen);
    }
    return JSON.parse(outStr);
  }

  // --- Graph AST Topological Analyzer (drives the Neural-Atlas Rule Flow view) ---
  function walkExprDeps(node, out) {
    if (!node || typeof node !== 'object') return;
    const op = node.op;
    if (op === 'param' && node.name) out.params.add(node.name);
    if (op === 'param_missing' && node.name) out.params.add(node.name);
    if (op === 'ref' && node.node) out.refs.add(node.node);
    if ((op === 'circumstance_eq' || op === 'circumstance_in' || op === 'set_intersects' || op === 'set_contains' || op === 'set_subset') && node.name) {
      out.circs.add(node.name);
    }
    if (node.label) out.labels.add(node.label);
    if (Array.isArray(node.cases)) {
      for (const c of node.cases) {
        if (c && c.name) {
          out.labels.add(c.name);
          if (node.label) out.labels.add(node.label + ':' + c.name);
        }
        walkExprDeps(c.cond, out);
        walkExprDeps(c.then, out);
      }
    }
    if (Array.isArray(node.tiers) && node.label) {
      for (let ti = 0; ti < node.tiers.length; ti++) {
        out.labels.add(node.label + ':tier_' + (ti + 1));
        if (node.tiers[ti].label) out.labels.add(node.label + ':' + node.tiers[ti].label);
      }
      out.labels.add(node.label + ':zero');
    }
    for (const k of ['lhs', 'rhs', 'expr', 'cond', 'then', 'else', 'default', 'input', 'base', 'metric']) {
      if (node[k]) walkExprDeps(node[k], out);
    }
    if (Array.isArray(node.args)) {
      for (const a of node.args) walkExprDeps(a, out);
    }
  }

  function extractExprGates(expr, parentId, out, seenIds) {
    if (!expr || typeof expr !== 'object') return;
    const seen = seenIds || new Map();
    const uniqId = (base) => {
      const n = (seen.get(base) || 0) + 1;
      seen.set(base, n);
      return n === 1 ? base : base + '#' + n;
    };
    if (expr.op === 'first_match' && Array.isArray(expr.cases)) {
      for (let ci = 0; ci < expr.cases.length; ci++) {
        const c = expr.cases[ci];
        if (!c) continue;
        const cname = c.name || ('case_' + (ci + 1));
        const deps = { params: new Set(), circs: new Set(), refs: new Set(), labels: new Set() };
        walkExprDeps(c.cond, deps);
        walkExprDeps(c.then, deps);
        const branchKeys = expr.label ? [expr.label + ':' + cname] : [cname];
        const gid = uniqId(parentId + ':' + (expr.label ? expr.label + ':' : '') + cname);
        out.push({
          kind: 'gate',
          id: gid,
          label: cname,
          parentNode: parentId,
          op: 'first_match',
          branchKeys,
          deps,
          description: 'Priority branch case `' + cname + '` inside `' + parentId + '`.',
        });
      }
      return;
    }
    if (expr.op === 'tag_if') {
      const deps = { params: new Set(), circs: new Set(), refs: new Set(), labels: new Set() };
      walkExprDeps(expr.cond, deps);
      const tname = expr.tag || expr.label || 'tag';
      const branchKeys = expr.label ? [expr.label + ':on'] : [];
      const gid = uniqId(parentId + ':' + (expr.label ? expr.label + ':' : '') + tname);
      out.push({
        kind: 'gate',
        id: gid,
        label: tname,
        tag: expr.tag || '',
        parentNode: parentId,
        op: 'tag_if',
        branchKeys,
        deps,
        description: 'Multi-label tag gate emitting `' + tname + '` into `' + parentId + '`.',
      });
      return;
    }
    if (expr.op === 'brackets' && Array.isArray(expr.tiers)) {
      const deps = { params: new Set(), circs: new Set(), refs: new Set(), labels: new Set() };
      walkExprDeps(expr.input, deps);
      for (let ti = 0; ti < expr.tiers.length; ti++) {
        const t = expr.tiers[ti] || {};
        const rateNum = parseRat(t.rate);
        const rateStr = Number.isFinite(rateNum) ? Math.round(rateNum * 100) + '%' : ('T' + (ti + 1));
        const tname = t.label || ('tier_' + (ti + 1));
        const branchKeys = [];
        if (expr.label) {
          branchKeys.push(expr.label + ':tier_' + (ti + 1));
          if (t.label) branchKeys.push(expr.label + ':' + t.label);
        }
        const gid = uniqId(parentId + ':' + (expr.label ? expr.label + ':' : '') + tname);
        out.push({
          kind: 'gate',
          id: gid,
          label: (expr.label ? expr.label + ' ' : '') + rateStr,
          parentNode: parentId,
          op: 'brackets',
          branchKeys,
          deps,
          description: 'Piecewise marginal bracket `' + rateStr + '`' + (expr.label ? ' (' + expr.label + ')' : '') + ' inside `' + parentId + '`.',
        });
      }
      return;
    }
    if (expr.op === 'when' && expr.label) {
      const deps = { params: new Set(), circs: new Set(), refs: new Set(), labels: new Set() };
      walkExprDeps(expr.cond, deps);
      const gid = uniqId(parentId + ':' + expr.label);
      out.push({
        kind: 'gate',
        id: gid,
        label: expr.label,
        parentNode: parentId,
        op: 'when',
        branchKeys: [expr.label + ':then'],
        deps,
        description: 'Conditional gate `' + expr.label + '` inside `' + parentId + '`.',
      });
    }
    for (const k of ['lhs', 'rhs', 'expr', 'then', 'else', 'default', 'input', 'base', 'metric']) {
      if (expr[k]) extractExprGates(expr[k], parentId, out, seen);
    }
    if (Array.isArray(expr.args)) {
      for (const a of expr.args) extractExprGates(a, parentId, out, seen);
    }
  }

  function analyzeGraphTopology(graph) {
    const nodes = Array.isArray(graph.nodes) ? graph.nodes : [];
    const params = Array.isArray(graph.params) ? graph.params : [];
    const circs = Array.isArray(graph.circumstances) ? graph.circumstances : [];
    const depthMap = new Map();
    const metaMap = new Map();

    for (const n of nodes) {
      const deps = { params: new Set(), circs: new Set(), refs: new Set(), labels: new Set() };
      walkExprDeps(n.expr, deps);
      const gates = [];
      extractExprGates(n.expr, n.id, gates);
      let d = 1;
      for (const r of deps.refs) {
        d = Math.max(d, (depthMap.get(r) || 1) + 1);
      }
      depthMap.set(n.id, d);
      metaMap.set(n.id, {
        id: n.id,
        description: n.description || '',
        citations: Array.isArray(n.citations) ? n.citations : [],
        op: (n.expr && n.expr.op) || 'expr',
        depth: d,
        deps,
        gates,
      });
    }

    const maxDepth = Math.max(1, ...Array.from(depthMap.values()));
    const columns = [];
    // Slab 0: Inputs (params + circumstances)
    const inputItems = [];
    for (const p of params) {
      inputItems.push({ kind: 'param', id: p.name, label: p.name, unit: p.unit || '', def: p });
    }
    for (const c of circs) {
      inputItems.push({ kind: c.kind === 'set' ? 'set_circ' : 'circ', id: c.name, label: c.name, def: c });
    }
    columns.push({ title: 'Embedding · Inputs', subtitle: inputItems.length + ' signals', items: inputItems, role: 'input' });

    let gateLayerCount = 0;
    for (let d = 1; d <= maxDepth; d++) {
      const layerNodes = nodes
        .filter((n) => depthMap.get(n.id) === d)
        .map((n) => Object.assign({ kind: 'node' }, metaMap.get(n.id)));
      if (layerNodes.length === 0) continue;

      // Insert real AST gate/clause/bracket sub-slabs ahead of this rule layer
      const layerGates = [];
      for (const ln of layerNodes) {
        for (const g of ln.gates || []) layerGates.push(g);
      }
      if (layerGates.length > 0) {
        if (layerGates.length >= 6) {
          const mid = Math.ceil(layerGates.length / 2);
          gateLayerCount++;
          columns.push({
            title: 'Gates ' + gateLayerCount + 'A',
            subtitle: mid + ' clauses',
            items: layerGates.slice(0, mid),
            role: 'gate',
          });
          columns.push({
            title: 'Gates ' + gateLayerCount + 'B',
            subtitle: (layerGates.length - mid) + ' clauses',
            items: layerGates.slice(mid),
            role: 'gate',
          });
        } else {
          gateLayerCount++;
          columns.push({
            title: 'Branch Gates ' + gateLayerCount,
            subtitle: layerGates.length + (layerGates.length === 1 ? ' gate' : ' gates'),
            items: layerGates,
            role: 'gate',
          });
        }
      }

      const isLast = d === maxDepth;
      columns.push({
        title: isLast ? 'Decision Head' : 'Rule Layer ' + d,
        subtitle: layerNodes.length + (layerNodes.length === 1 ? ' rule' : ' rules'),
        items: layerNodes,
        role: isLast ? 'output' : 'hidden',
      });
    }
    return { columns, metaMap, maxDepth };
  }

  // --- Studio State ---
  const state = {
    preset: null,
    graph: null,
    topology: null,
    records: [],
    recordIdx: 0,
    scrubberMode: 'axis', // 'axis' | 'records'
    activeView: 'flow',   // 'flow' | 'plane3d' | 'cadence' | 'params'
    planeMode: 'atlas2d', // 'atlas2d' | 'tune2d'
    axisX: '',
    axisY: '',
    zOutput: '',
    primaryOutput: '',
    sweepAxis: '',
    tuneObjective: 'f1',
    optObjective: '',
    optDirection: 'maximize',
    flipTarget: '',
    flipStart: null,
    params: {},           // name -> exact string or null
    circumstances: {},    // name -> string | string[] | null
    evalRes: null,
    explainRes: null,
    rankRes: null,
    atlas1dRes: null,
    atlas2dRes: null,
    opt2dRes: null,
    flip2dRes: null,
    tune2dRes: null,
    scene3d: null,
    selectedCellIdx: -1,
    hoveredCellIdx: -1,
    pinnedFlowNode: null,
    hoveredFlowNode: null,
    flowPulse: true,
    flowCam: { yaw: -0.34, pitch: 0.16, dist: 5.45, panX: 0, panY: -0.02, spin: false },
    showWire: true,
    showOptBeacon: true,
    showFlipArc: true,
    zScale: 1.45,
    camSpin: false,
    cadenceMode: 'skip', // 'skip' | 'grid' | 'dense'
    cadenceTilt: true,
    cadencePlaying: true,
    cadenceT: 0,
    cadencePlan: null,
    playing: false,
    playTimer: null,
    cam: { yaw: -0.72, pitch: 0.46, dist: 4.15, panX: 0, panY: 0.04 },
  };

  function parseJsonlRecords(jsonl) {
    if (!jsonl) return [];
    const out = [];
    for (const line of jsonl.split('\n')) {
      const t = line.trim();
      if (!t) continue;
      try {
        out.push(JSON.parse(t));
      } catch (_e) {}
    }
    return out;
  }

  function defaultStateForGraph(graph) {
    const params = {};
    const circumstances = {};
    for (const p of graph.params || []) {
      if (p.default !== undefined && p.default !== null) {
        params[p.name] = String(p.default);
      } else if (p.min !== undefined && p.max !== undefined) {
        const mid = Math.round((parseRat(p.min) + parseRat(p.max)) / 2);
        params[p.name] = String(Number.isFinite(mid) ? mid : 0);
      }
    }
    for (const c of graph.circumstances || []) {
      if (c.kind === 'set') {
        circumstances[c.name] = Array.isArray(c.default) ? c.default.slice() : [];
      } else if (c.default !== undefined && c.default !== null) {
        circumstances[c.name] = String(c.default);
      } else if (Array.isArray(c.values) && c.values.length > 0) {
        circumstances[c.name] = String(c.values[0]);
      }
    }
    return { params, circumstances };
  }

  function allNodeIds(graph) {
    return (graph.nodes || []).map((n) => n.id);
  }

  function inferNodeTypes(graph) {
    const types = new Map();
    const unify = (a, b) => {
      if (!a || a === 'any') return b || 'any';
      if (!b || b === 'any') return a;
      return a;
    };
    const inferExpr = (expr) => {
      if (!expr || typeof expr !== 'object') return 'any';
      switch (expr.op) {
        case 'const':
        case 'param':
        case 'add':
        case 'sub':
        case 'mul':
        case 'scale':
        case 'clamp':
        case 'min':
        case 'max':
        case 'brackets':
        case 'linear_phaseout':
          return 'num';
        case 'sym':
          return 'sym';
        case 'tags':
        case 'tag_if':
        case 'set_union':
        case 'set_diff':
          return 'set';
        case 'unresolved':
        case 'outside_scope':
          return 'any';
        case 'ref':
          return types.get(expr.node) || 'any';
        case 'when':
          return unify(inferExpr(expr.then), inferExpr(expr.else));
        case 'first_match': {
          let t = 'any';
          for (const c of expr.cases || []) t = unify(t, inferExpr(c && c.then));
          return unify(t, inferExpr(expr.default));
        }
        default:
          return 'any';
      }
    };
    const nodes = graph.nodes || [];
    for (let pass = 0; pass < Math.max(1, nodes.length); pass++) {
      let changed = false;
      for (const n of nodes) {
        const t = inferExpr(n.expr);
        if (types.get(n.id) !== t) {
          types.set(n.id, t);
          changed = true;
        }
      }
      if (!changed) break;
    }
    return types;
  }

  function numericNodeIds(graph) {
    const types = inferNodeTypes(graph);
    return (graph.nodes || []).filter((n) => types.get(n.id) === 'num').map((n) => n.id);
  }

  function boundedParams(graph) {
    return (graph.params || []).filter((p) => p.min !== undefined && p.max !== undefined);
  }

  function applyRecordToState(rec) {
    if (!rec) return;
    const base = defaultStateForGraph(state.graph);
    // Preserve current tunable parameters (axisX, axisY) if not specified on record.
    for (const [k, v] of Object.entries(state.params)) {
      if (k === state.axisX || k === state.axisY) base.params[k] = v;
    }
    if (rec.params) {
      for (const [k, v] of Object.entries(rec.params)) {
        base.params[k] = v === null ? null : String(v);
      }
    }
    if (rec.circumstances) {
      for (const [k, v] of Object.entries(rec.circumstances)) {
        base.circumstances[k] = Array.isArray(v) ? v.slice() : (v === null ? null : String(v));
      }
    }
    state.params = base.params;
    state.circumstances = base.circumstances;
  }

  // --- WASM Recomputation Pipelines ---
  function recomputePoint() {
    if (!wasmExports || !state.graph) return;
    const outs = allNodeIds(state.graph);
    const reqBase = {
      graph: state.graph,
      circumstances: state.circumstances,
      params: state.params,
      outputs: outs,
    };
    state.evalRes = callWasm('graphula_wasm_eval', reqBase);
    state.rankRes = callWasm('graphula_wasm_rank_axes', reqBase);
    state.explainRes = callWasm('graphula_wasm_explain', {
      graph: state.graph,
      circumstances: state.circumstances,
      params: state.params,
      outputs: state.primaryOutput ? [state.primaryOutput] : outs.slice(-1),
      targets: state.flipTarget ? [state.flipTarget] : [],
    });

    if (state.sweepAxis) {
      state.atlas1dRes = callWasm('graphula_wasm_atlas', {
        graph: state.graph,
        axis: state.sweepAxis,
        circumstances: state.circumstances,
        params: state.params,
        outputs: state.primaryOutput ? [state.primaryOutput] : outs.slice(-1),
      });
    } else {
      state.atlas1dRes = null;
    }

    renderHeroStats();
    renderInspector();
    renderScrubberUI();
    drawRuleFlow(performance.now());
  }

  function recomputePlane3D() {
    if (!wasmExports || !state.graph) return;
    const bp = boundedParams(state.graph);
    if (bp.length < 2 || !state.axisX || !state.axisY || state.axisX === state.axisY) {
      state.scene3d = null;
      redrawWebGL();
      return;
    }

    if (state.planeMode === 'tune2d' && state.preset && state.preset.jsonl) {
      state.tune2dRes = callWasm('graphula_wasm_tune2d', {
        graph: state.graph,
        axis_x: state.axisX,
        axis_y: state.axisY,
        output: state.primaryOutput || state.preset.primaryOutput || 'verdict',
        positive: state.preset.positive || 'impersonation',
        objective: state.tuneObjective,
        jsonl: state.preset.jsonl,
      });
      state.scene3d = buildTune2DScene(state.tune2dRes);
    } else {
      const outs = allNodeIds(state.graph);
      state.atlas2dRes = callWasm('graphula_wasm_atlas2d', {
        graph: state.graph,
        axis_x: state.axisX,
        axis_y: state.axisY,
        circumstances: state.circumstances,
        params: state.params,
        outputs: outs,
        max_cells: 1024,
      });

      state.opt2dRes = null;
      if (state.showOptBeacon && state.optObjective) {
        const res = callWasm('graphula_wasm_optimize2d', {
          graph: state.graph,
          axis_x: state.axisX,
          axis_y: state.axisY,
          objective: state.optObjective,
          direction: state.optDirection,
          circumstances: state.circumstances,
          params: state.params,
          outputs: outs,
          max_cells: 1024,
        });
        if (res && res.ok) state.opt2dRes = res;
      }

      state.flip2dRes = null;
      if (state.showFlipArc && state.flipTarget) {
        const startX = (state.flipStart && state.flipStart.x) || state.params[state.axisX];
        const startY = (state.flipStart && state.flipStart.y) || state.params[state.axisY];
        if (startX !== undefined && startX !== null && startY !== undefined && startY !== null) {
          const res = callWasm('graphula_wasm_flip2d', {
            graph: state.graph,
            axis_x: state.axisX,
            axis_y: state.axisY,
            at_x: String(startX),
            at_y: String(startY),
            targets: [state.flipTarget],
            circumstances: state.circumstances,
            params: state.params,
            outputs: outs,
            max_cells: 1024,
          });
          if (res && res.ok) state.flip2dRes = res;
        }
      }

      state.scene3d = buildAtlas2DScene(state.atlas2dRes, state.opt2dRes, state.flip2dRes);
    }

    if (state.scene3d && state.scene3d.cells.length > 0) {
      state.selectedCellIdx = Math.min(Math.max(state.scene3d.defaultIdx || 0, 0), state.scene3d.cells.length - 1);
    } else {
      state.selectedCellIdx = -1;
    }

    renderHeroStats();
    renderInspector();
    redrawWebGL();
    state.cadencePlan = buildCadencePlan(state.scene3d);
    if (state.activeView === 'cadence') drawCadenceCompare();
  }

  // --- Scene Builders for Plane 3D ---
  const SPECTRAL = [
    '#22d3ee', '#3b82f6', '#a78bfa', '#10b981', '#f59e0b', '#38bdf8',
    '#818cf8', '#14b8a6', '#f97316', '#c084fc', '#06b6d4', '#eab308',
  ];

  function normS(v, lo, hi) {
    const sp = hi - lo;
    if (!Number.isFinite(v) || !Number.isFinite(sp) || Math.abs(sp) < 1e-12) return 0;
    return ((v - lo) / sp) * 2 - 1;
  }
  function normH(v, lo, hi) {
    const sp = hi - lo;
    if (!Number.isFinite(v)) return 0.08;
    const t = Math.abs(sp) < 1e-12 ? 0.5 : Math.max(0, Math.min(1, (v - lo) / sp));
    return 0.08 + t * 0.88;
  }

  function buildAtlas2DScene(atlas, opt, flip) {
    if (!atlas || !atlas.ok || !Array.isArray(atlas.regimes)) return null;
    const xLo = parseRat(atlas.x_range[0]);
    const xHi = parseRat(atlas.x_range[1]);
    const yLo = parseRat(atlas.y_range[0]);
    const yHi = parseRat(atlas.y_range[1]);
    const zOut = state.zOutput;

    let zMin = Infinity;
    let zMax = -Infinity;
    const evalVertexZ = (reg, vx, vy) => {
      if (zOut) {
        if (reg.outputs && reg.outputs[zOut] && reg.outputs[zOut].affine) {
          const a = reg.outputs[zOut].affine;
          return parseRat(a.ax) * vx + parseRat(a.ay) * vy + parseRat(a.c);
        }
        if (reg.outputs && reg.outputs[zOut] && reg.outputs[zOut].at_witness && reg.outputs[zOut].at_witness.status === 'determined' && reg.outputs[zOut].at_witness.type === 'num') {
          return parseRat(reg.outputs[zOut].at_witness.value);
        }
        return null;
      }
      return reg.index + 1;
    };

    const perRegZ = atlas.regimes.map((reg) => {
      const verts = reg.vertices || [];
      return verts.map((pt) => {
        const zv = evalVertexZ(reg, parseRat(pt.x), parseRat(pt.y));
        if (zv !== null && Number.isFinite(zv)) {
          zMin = Math.min(zMin, zv);
          zMax = Math.max(zMax, zv);
        }
        return zv;
      });
    });
    if (!Number.isFinite(zMin)) { zMin = 0; zMax = 1; }
    const totalArea = parseRat(atlas.total_area) || 1;
    const bestOptIdx = opt && opt.best ? opt.best.regime_index : -1;

    const cells = atlas.regimes.map((reg, idx) => {
      const verts = reg.vertices || [];
      const zs = perRegZ[idx];
      const pts = verts.map((pt, vi) => [
        normS(parseRat(pt.x), xLo, xHi),
        normS(parseRat(pt.y), yLo, yHi),
        zs[vi] === null ? 0.06 : normH(zs[vi], zMin, zMax),
      ]);
      const wxRaw = reg.witness[0], wyRaw = reg.witness[1];
      const wzVal = evalVertexZ(reg, parseRat(wxRaw), parseRat(wyRaw));
      const areaPct = ((parseRat(reg.area) / totalArea) * 100).toFixed(1) + '%';
      const hasRefusal = Object.values(reg.outputs || {}).some((o) => o.at_witness && o.at_witness.status !== 'determined');
      const isOpt = reg.index === bestOptIdx;
      return {
        id: 'R' + reg.index,
        role: isOpt ? 'optimal' : (hasRefusal ? 'refusal' : 'regime'),
        color: hasRefusal ? '#64748b' : SPECTRAL[reg.index % SPECTRAL.length],
        pts,
        witness: [normS(parseRat(wxRaw), xLo, xHi), normS(parseRat(wyRaw), yLo, yHi), wzVal === null ? 0.06 : normH(wzVal, zMin, zMax)],
        witnessX: String(wxRaw),
        witnessY: String(wyRaw),
        area: String(reg.area),
        areaPct,
        formulas: reg.formulas || {},
        outputs: reg.outputs || {},
        branches: reg.active_branches || [],
        citations: reg.citations || [],
      };
    });

    const beacons = [];
    if (opt && opt.best) {
      const ox = parseRat(opt.best.optimal_x), oy = parseRat(opt.best.optimal_y);
      const oz = zOut === opt.objective ? parseRat(opt.best.objective_value) : (
        opt.best.outputs && opt.best.outputs[zOut] && opt.best.outputs[zOut].value
          ? parseRat(opt.best.outputs[zOut].value)
          : zMax
      );
      beacons.push({
        kind: 'optimum',
        color: '#f59e0b',
        label: opt.direction + ' ' + opt.objective,
        pos: [normS(ox, xLo, xHi), normS(oy, yLo, yHi), normH(oz, zMin, zMax)],
      });
    }

    let flipArc = null;
    if (flip && flip.best) {
      const sxRaw = (state.flipStart && state.flipStart.x) || state.params[state.axisX];
      const syRaw = (state.flipStart && state.flipStart.y) || state.params[state.axisY];
      const sx = parseRat(sxRaw), sy = parseRat(syRaw);
      const tx = parseRat(flip.best.target_x), ty = parseRat(flip.best.target_y);
      const sz = 0.45, tz = 0.58;
      const from = [normS(sx, xLo, xHi), normS(sy, yLo, yHi), sz];
      const to = [normS(tx, xLo, xHi), normS(ty, yLo, yHi), tz];
      beacons.push({ kind: 'start', color: '#22d3ee', label: 'Start', pos: from });
      beacons.push({ kind: 'flip_target', color: '#fbbf24', label: 'Flip Target', pos: to });
      flipArc = { from, to };
    }

    return {
      mode: 'atlas2d',
      cellsListed: true,
      axisX: atlas.axis_x,
      axisY: atlas.axis_y,
      axisZ: zOut || 'regime tier',
      xRange: atlas.x_range,
      yRange: atlas.y_range,
      cells,
      beacons,
      flipArc,
      marginBox: null,
      defaultIdx: bestOptIdx >= 0 ? bestOptIdx : 0,
    };
  }

  function buildTune2DScene(rep) {
    if (!rep || !rep.ok) return null;
    const xLo = parseRat(rep.x_lo !== undefined ? rep.x_lo : (state.graph.params.find((p) => p.name === state.axisX) || {}).min);
    const xHi = parseRat(rep.x_hi !== undefined ? rep.x_hi : (state.graph.params.find((p) => p.name === state.axisX) || {}).max);
    const yLo = parseRat(rep.y_lo !== undefined ? rep.y_lo : (state.graph.params.find((p) => p.name === state.axisY) || {}).min);
    const yHi = parseRat(rep.y_hi !== undefined ? rep.y_hi : (state.graph.params.find((p) => p.name === state.axisY) || {}).max);

    let rawCells;
    if (Array.isArray(rep.cells) && rep.cells.length > 0) {
      rawCells = rep.cells;
    } else {
      const seen = new Set();
      rawCells = [];
      for (const c of [rep.best, ...(rep.pareto_frontier || [])]) {
        if (c && !seen.has(c.index)) {
          seen.add(c.index);
          rawCells.push(c);
        }
      }
    }
    const bestIdx = rep.best ? rep.best.index : -1;
    const bestRegionCells = new Set((rep.best_region && rep.best_region.cells) || []);
    const paretoSet = new Set((rep.pareto_frontier || []).map((c) => c.index));

    let maxCost = 0;
    for (const c of rawCells) maxCost = Math.max(maxCost, parseRat(c.weighted_cost) || 0);

    const metricH = (c) => {
      if (!c.feasible) return 0.08;
      if (state.tuneObjective === 'cost') {
        if (maxCost <= 0) return 0.92;
        return 0.08 + (1 - (parseRat(c.weighted_cost) || 0) / maxCost) * 0.88;
      }
      const val = parseRat(c[state.tuneObjective]);
      return Number.isFinite(val) ? 0.08 + Math.max(0, Math.min(1, val)) * 0.88 : 0.12;
    };

    const colorFor = (c) => {
      if (!c.feasible) return '#7f1d1d';
      const v = parseRat(state.tuneObjective === 'cost' ? c.f1 : (c[state.tuneObjective] || c.f1));
      if (!Number.isFinite(v)) return '#475569';
      if (v >= 0.95) return '#10b981';
      if (v >= 0.85) return '#22d3ee';
      if (v >= 0.70) return '#a78bfa';
      if (v >= 0.50) return '#f59e0b';
      return '#475569';
    };

    let defaultIdx = 0;
    const cells = rawCells.map((c, pos) => {
      if (c.index === bestIdx) defaultIdx = pos;
      const h = metricH(c);
      const pts = (c.vertices || []).map((pt) => [normS(parseRat(pt.x), xLo, xHi), normS(parseRat(pt.y), yLo, yHi), h]);
      const isBest = c.index === bestIdx;
      const isPlateau = !isBest && bestRegionCells.has(c.index);
      const isPareto = paretoSet.has(c.index);
      return {
        id: 'C' + c.index,
        role: isBest ? 'optimal' : (isPlateau ? 'plateau' : (isPareto && c.feasible ? 'pareto' : (c.feasible ? 'feasible' : 'infeasible'))),
        color: colorFor(c),
        pts,
        witness: [normS(parseRat(c.witness.x), xLo, xHi), normS(parseRat(c.witness.y), yLo, yHi), h],
        witnessX: String(c.witness.x),
        witnessY: String(c.witness.y),
        area: String(c.area),
        areaPct: formatPctExact(c.area_fraction),
        tuneCell: c,
        branches: [],
        citations: [],
      };
    });

    const beacons = [];
    let marginBox = null;
    if (rep.best_region && rep.best) {
      const bh = metricH(rep.best);
      const rx = parseRat(rep.best_region.witness.x);
      const ry = parseRat(rep.best_region.witness.y);
      beacons.push({
        kind: 'optimum',
        color: '#f59e0b',
        label: 'Max-Margin Witness',
        pos: [normS(rx, xLo, xHi), normS(ry, yLo, yHi), bh],
      });
      const m = parseRat(rep.best_region.margin);
      if (Number.isFinite(m) && m > 0) {
        const dx = m * (xHi - xLo);
        const dy = m * (yHi - yLo);
        marginBox = {
          x0: normS(rx - dx, xLo, xHi),
          x1: normS(rx + dx, xLo, xHi),
          y0: normS(ry - dy, yLo, yHi),
          y1: normS(ry + dy, yLo, yHi),
          z: bh,
        };
      }
    }
    for (const pc of rep.pareto_frontier || []) {
      if (pc.index === bestIdx) continue;
      beacons.push({
        kind: 'pareto',
        color: '#a78bfa',
        label: 'Pareto C' + pc.index,
        pos: [normS(parseRat(pc.witness.x), xLo, xHi), normS(parseRat(pc.witness.y), yLo, yHi), metricH(pc)],
      });
    }

    return {
      mode: 'tune2d',
      cellsListed: rep.cells_listed !== false,
      axisX: state.axisX,
      axisY: state.axisY,
      axisZ: state.tuneObjective,
      xRange: [String(xLo), String(xHi)],
      yRange: [String(yLo), String(yHi)],
      cells,
      beacons,
      flipArc: null,
      marginBox,
      defaultIdx,
    };
  }

  // --- View 1: True 3D Transformer-Style Glass-Slab & Fiber-Optic Rule Flow ---
  let flowHitBoxes = [];

  function layerHue(colIdx, totalCols, role) {
    if (colIdx === 0 || role === 'input') return { hex: '#22d3ee', rgb: '34,211,238' };
    if (colIdx === totalCols - 1 || role === 'output') return { hex: '#f59e0b', rgb: '245,158,11' };
    const t = totalCols <= 2 ? 0.5 : (colIdx - 1) / Math.max(totalCols - 2, 1);
    if (t < 0.34) return { hex: '#38bdf8', rgb: '56,189,248' };
    if (t < 0.67) return { hex: '#818cf8', rgb: '129,140,248' };
    return { hex: '#c084fc', rgb: '192,132,252' };
  }

  function isNodeActiveInEval(item, evalRes) {
    if (!evalRes || !evalRes.ok) return true;
    const activeBranches = new Set(evalRes.active_branches || []);
    if (item.kind === 'gate') {
      if (item.op === 'tag_if' && item.tag && evalRes.outputs && evalRes.outputs[item.parentNode]) {
        const out = evalRes.outputs[item.parentNode];
        if (out.status === 'determined' && out.type === 'set' && Array.isArray(out.tags)) {
          if (out.tags.includes(item.tag)) return true;
        }
      }
      for (const bk of item.branchKeys || []) {
        if (!bk) continue;
        if (activeBranches.has(bk)) return true;
        if (!bk.includes(':')) {
          for (const ab of activeBranches) {
            if (ab === bk || ab.endsWith(':' + bk)) return true;
          }
        }
      }
      return false;
    }
    if (item.kind !== 'node') return true;
    const out = evalRes.outputs && evalRes.outputs[item.id];
    if (out && out.status && out.status !== 'determined') return true;
    if (item.deps && item.deps.labels && item.deps.labels.size > 0) {
      for (const lbl of item.deps.labels) {
        if (activeBranches.has(lbl)) return true;
        for (const ab of activeBranches) {
          if (ab.startsWith(lbl + ':') || ab === lbl) return true;
        }
      }
      return activeBranches.size === 0;
    }
    return true;
  }

  function flowMVP(w, h) {
    const fc = state.flowCam;
    const cp = Math.cos(fc.pitch), sp = Math.sin(fc.pitch);
    const cy = Math.cos(fc.yaw), sy = Math.sin(fc.yaw);
    const tx = fc.panX, ty = fc.panY, tz = 0;
    const eye = [tx + fc.dist * cp * sy, ty + fc.dist * sp, tz + fc.dist * cp * cy];
    const mvp = matMul(perspective(Math.PI / 4.3, Math.max(w, 1) / Math.max(h, 1), 0.1, 45), lookAt(eye, [tx, ty, tz], [0, 1, 0]));
    return { mvp, eye };
  }

  function projectFlowPt(mvp, w, h, p3) {
    const x = mvp[0]*p3[0] + mvp[4]*p3[1] + mvp[8]*p3[2] + mvp[12];
    const y = mvp[1]*p3[0] + mvp[5]*p3[1] + mvp[9]*p3[2] + mvp[13];
    const z = mvp[2]*p3[0] + mvp[6]*p3[1] + mvp[10]*p3[2] + mvp[14];
    const pw = mvp[3]*p3[0] + mvp[7]*p3[1] + mvp[11]*p3[2] + mvp[15];
    if (pw <= 0.12) return null;
    return {
      x: ((x / pw) * 0.5 + 0.5) * w,
      y: (1 - ((y / pw) * 0.5 + 0.5)) * h,
      z: z / pw,
      pw,
    };
  }

  function draw3DFloorGrid(ctx, mvp, cw, ch) {
    const floorY = -1.22;
    ctx.save();
    ctx.lineWidth = 1;
    for (let ix = -6; ix <= 6; ix++) {
      const x = ix * 0.52;
      const a = projectFlowPt(mvp, cw, ch, [x, floorY, -1.35]);
      const b = projectFlowPt(mvp, cw, ch, [x, floorY, 1.35]);
      if (!a || !b) continue;
      const fade = 1 - Math.abs(ix) / 7;
      ctx.strokeStyle = 'rgba(56, 189, 248,' + (0.045 + fade * 0.065).toFixed(3) + ')';
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }
    for (let iz = -3; iz <= 3; iz++) {
      const z = iz * 0.42;
      const a = projectFlowPt(mvp, cw, ch, [-3.12, floorY, z]);
      const b = projectFlowPt(mvp, cw, ch, [3.12, floorY, z]);
      if (!a || !b) continue;
      const fade = 1 - Math.abs(iz) / 4;
      ctx.strokeStyle = 'rgba(129, 140, 248,' + (0.04 + fade * 0.06).toFixed(3) + ')';
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }
    ctx.restore();
  }

  function draw3DBezierFiber(ctx, mvp, cw, ch, p0, c1, c2, p3, rgbStart, rgbEnd, alpha, lineWidth) {
    const steps = 14;
    const pts = [];
    for (let s = 0; s <= steps; s++) {
      const t = s / steps, mt = 1 - t;
      const x = mt*mt*mt*p0[0] + 3*mt*mt*t*c1[0] + 3*mt*t*t*c2[0] + t*t*t*p3[0];
      const y = mt*mt*mt*p0[1] + 3*mt*mt*t*c1[1] + 3*mt*t*t*c2[1] + t*t*t*p3[1];
      const z = mt*mt*mt*p0[2] + 3*mt*mt*t*c1[2] + 3*mt*t*t*c2[2] + t*t*t*p3[2];
      const pr = projectFlowPt(mvp, cw, ch, [x, y, z]);
      if (!pr) return null;
      pts.push(pr);
    }
    const first = pts[0], last = pts[pts.length - 1];
    const grad = ctx.createLinearGradient(first.x, first.y, last.x, last.y);
    grad.addColorStop(0, 'rgba(' + rgbStart + ',' + alpha + ')');
    grad.addColorStop(1, 'rgba(' + rgbEnd + ',' + alpha + ')');
    ctx.strokeStyle = grad;
    ctx.lineWidth = lineWidth;
    ctx.beginPath();
    ctx.moveTo(first.x, first.y);
    for (let i = 1; i < pts.length; i++) ctx.lineTo(pts[i].x, pts[i].y);
    ctx.stroke();
    return pts;
  }

  function buildFlowEdges(entries, posByKey, firstSlabEntries) {
    const edges = [];
    const gatesByParent = new Map();
    for (const entry of entries) {
      if (entry.item.kind === 'gate') {
        if (!gatesByParent.has(entry.item.parentNode)) gatesByParent.set(entry.item.parentNode, []);
        gatesByParent.get(entry.item.parentNode).push(entry);
      }
    }
    for (const entry of entries) {
      if (entry.item.kind === 'gate') {
        const deps = entry.item.deps;
        let linked = false;
        for (const r of deps.refs) {
          const src = posByKey.get('node:' + r);
          if (src) { edges.push({ src, dst: entry, active: src.active && entry.active }); linked = true; }
        }
        for (const p of deps.params) {
          const src = posByKey.get('in:' + p);
          if (src) { edges.push({ src, dst: entry, active: entry.active }); linked = true; }
        }
        for (const c of deps.circs) {
          const src = posByKey.get('in:' + c);
          if (src) { edges.push({ src, dst: entry, active: entry.active }); linked = true; }
        }
        if (!linked && firstSlabEntries && firstSlabEntries.length > 0) {
          edges.push({ src: firstSlabEntries[0], dst: entry, active: entry.active });
        }
      } else if (entry.item.kind === 'node') {
        const myGates = gatesByParent.get(entry.item.id) || [];
        const coveredParams = new Set();
        const coveredCircs = new Set();
        const coveredRefs = new Set();
        for (const g of myGates) {
          edges.push({ src: g, dst: entry, active: g.active && entry.active });
          if (g.item.deps) {
            for (const p of g.item.deps.params) coveredParams.add(p);
            for (const c of g.item.deps.circs) coveredCircs.add(c);
            for (const r of g.item.deps.refs) coveredRefs.add(r);
          }
        }
        // Keep direct wires for any AST dependency not already routed through this node's gates
        const deps = entry.item.deps;
        for (const p of deps.params) {
          if (coveredParams.has(p)) continue;
          const src = posByKey.get('in:' + p);
          if (src) edges.push({ src, dst: entry, active: entry.active });
        }
        for (const c of deps.circs) {
          if (coveredCircs.has(c)) continue;
          const src = posByKey.get('in:' + c);
          if (src) edges.push({ src, dst: entry, active: entry.active });
        }
        for (const r of deps.refs) {
          if (coveredRefs.has(r)) continue;
          const src = posByKey.get('node:' + r);
          if (src) edges.push({ src, dst: entry, active: src.active && entry.active });
        }
      }
    }
    return edges;
  }

  function drawRuleFlow(ts) {
    const canvas = document.getElementById('flow-canvas');
    if (!canvas || !state.topology) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.round(rect.width * dpr);
    const h = Math.round(rect.height * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    const ctx = canvas.getContext('2d');
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const cw = rect.width;
    const ch = rect.height;

    // Deep obsidian cosmic nebula backdrop
    const bg = ctx.createRadialGradient(cw * 0.48, ch * 0.48, 24, cw * 0.5, ch * 0.5, Math.max(cw, ch) * 0.72);
    bg.addColorStop(0, '#0f1e3d');
    bg.addColorStop(0.5, '#070d1d');
    bg.addColorStop(1, '#03060e');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, cw, ch);

    const { mvp, eye } = flowMVP(cw, ch);
    draw3DFloorGrid(ctx, mvp, cw, ch);

    const cols = state.topology.columns;
    const nCols = cols.length;
    const xSpan = Math.min(4.2, Math.max(2.6, (nCols - 1) * 0.72));
    const slabH = 0.88;
    const slabD = 0.62;

    const posByKey = new Map();
    const slabs3d = [];
    flowHitBoxes = [];

    for (let ci = 0; ci < nCols; ci++) {
      const col = cols[ci];
      const sx = nCols === 1 ? 0 : -xSpan * 0.5 + (ci / (nCols - 1)) * xSpan;
      const hue = layerHue(ci, nCols, col.role);
      const count = Math.max(col.items.length, 1);
      const halfH = col.role === 'input' || col.role === 'output' ? slabH : slabH * 0.88;
      const halfD = col.role === 'input' || col.role === 'output' ? slabD : slabD * 0.90;
      const slabCenterPr = projectFlowPt(mvp, cw, ch, [sx, 0, 0]);
      const distEye = Math.hypot(sx - eye[0], -eye[1], -eye[2]);

      const entries = [];
      for (let ii = 0; ii < col.items.length; ii++) {
        const item = col.items[ii];
        const fracY = count === 1 ? 0.5 : (ii + 0.5) / count;
        const py = halfH * 0.82 - fracY * (halfH * 1.64);
        // Distribute ports across Z depth on the 3D glass slab so orbiting shows true depth parallax!
        const zSpread = count <= 1 ? 0 : Math.sin((ii + 0.6) * 2.15) * (halfD * 0.68);
        const p3 = [sx, py, zSpread];
        const pr = projectFlowPt(mvp, cw, ch, p3);
        const active = isNodeActiveInEval(item, state.evalRes);
        const key = (item.kind === 'node' ? 'node:' : (item.kind === 'gate' ? 'gate:' : 'in:')) + item.id;
        const entry = {
          p3,
          x: pr ? pr.x : -999,
          y: pr ? pr.y : -999,
          pw: pr ? pr.pw : 5,
          colIdx: ci,
          hue,
          item,
          active,
          key,
        };
        posByKey.set(key, entry);
        entries.push(entry);
        flowHitBoxes.push(entry);
      }

      slabs3d.push({
        ci,
        sx,
        halfH,
        halfD,
        hue,
        col,
        entries,
        distEye,
        centerPr: slabCenterPr,
      });
    }

    // Left Input Orb & Right Decision Verdict Orb in 3D space
    const leftOrb3 = [-xSpan * 0.5 - 0.82, 0, 0];
    const rightOrb3 = [xSpan * 0.5 + 0.82, 0, 0];
    const leftOrbPr = projectFlowPt(mvp, cw, ch, leftOrb3);
    const rightOrbPr = projectFlowPt(mvp, cw, ch, rightOrb3);

    // Build real 3D AST dependency edges (connecting inputs -> gates -> nodes -> decision head)
    const edges = buildFlowEdges(flowHitBoxes, posByKey, slabs3d[0] ? slabs3d[0].entries : []);

    const focusNode = state.pinnedFlowNode || state.hoveredFlowNode;
    const pulseT = state.flowPulse ? ((ts || 0) * 0.00046) % 1 : 0.35;

    // 1. Draw translucent 3D glass slabs (back-to-front painter's order!)
    const sortedSlabs = slabs3d.slice().sort((a, b) => b.distEye - a.distEye);
    for (const s of sortedSlabs) {
      const c0 = projectFlowPt(mvp, cw, ch, [s.sx, s.halfH, -s.halfD]);
      const c1 = projectFlowPt(mvp, cw, ch, [s.sx, s.halfH, s.halfD]);
      const c2 = projectFlowPt(mvp, cw, ch, [s.sx, -s.halfH, s.halfD]);
      const c3 = projectFlowPt(mvp, cw, ch, [s.sx, -s.halfH, -s.halfD]);
      if (!c0 || !c1 || !c2 || !c3) continue;

      // Subtle floor reflection bar underneath each slab
      const f0 = projectFlowPt(mvp, cw, ch, [s.sx, -1.22, -s.halfD]);
      const f1 = projectFlowPt(mvp, cw, ch, [s.sx, -1.22, s.halfD]);
      if (f0 && f1) {
        ctx.save();
        ctx.strokeStyle = 'rgba(' + s.hue.rgb + ',0.22)';
        ctx.lineWidth = s.col.role === 'input' || s.col.role === 'output' ? 4 : 2;
        ctx.beginPath();
        ctx.moveTo(f0.x, f0.y);
        ctx.lineTo(f1.x, f1.y);
        ctx.stroke();
        ctx.restore();
      }

      // Translucent glass slab fill
      ctx.save();
      const grad = ctx.createLinearGradient(c0.x, c0.y, c2.x, c2.y);
      const isEnd = s.col.role === 'input' || s.col.role === 'output';
      grad.addColorStop(0, 'rgba(' + s.hue.rgb + ',' + (isEnd ? '0.16' : '0.10') + ')');
      grad.addColorStop(0.5, 'rgba(' + s.hue.rgb + ',' + (isEnd ? '0.07' : '0.045') + ')');
      grad.addColorStop(1, 'rgba(' + s.hue.rgb + ',' + (isEnd ? '0.14' : '0.08') + ')');
      ctx.fillStyle = grad;
      ctx.beginPath();
      ctx.moveTo(c0.x, c0.y);
      ctx.lineTo(c1.x, c1.y);
      ctx.lineTo(c2.x, c2.y);
      ctx.lineTo(c3.x, c3.y);
      ctx.closePath();
      ctx.fill();

      // Frosted internal vertical neural lattice bars (Neural Atlas slice texture)
      ctx.strokeStyle = 'rgba(' + s.hue.rgb + ',0.16)';
      ctx.lineWidth = 0.85;
      for (let r = 1; r <= 4; r++) {
        const zf = -s.halfD + (r / 5) * (s.halfD * 2);
        const rt = projectFlowPt(mvp, cw, ch, [s.sx, s.halfH, zf]);
        const rb = projectFlowPt(mvp, cw, ch, [s.sx, -s.halfH, zf]);
        if (rt && rb) {
          ctx.beginPath();
          ctx.moveTo(rt.x, rt.y);
          ctx.lineTo(rb.x, rb.y);
          ctx.stroke();
        }
      }

      // Luminous glowing neon slab frame rails
      ctx.strokeStyle = 'rgba(' + s.hue.rgb + ',' + (isEnd ? '0.88' : '0.52') + ')';
      ctx.lineWidth = isEnd ? 2.2 : 1.3;
      ctx.beginPath();
      ctx.moveTo(c0.x, c0.y);
      ctx.lineTo(c1.x, c1.y);
      ctx.lineTo(c2.x, c2.y);
      ctx.lineTo(c3.x, c3.y);
      ctx.closePath();
      ctx.stroke();

      // Front-edge neon highlight spine
      ctx.strokeStyle = 'rgba(255,255,255,' + (isEnd ? '0.55' : '0.24') + ')';
      ctx.lineWidth = isEnd ? 1.5 : 0.9;
      ctx.beginPath();
      ctx.moveTo(c1.x, c1.y);
      ctx.lineTo(c2.x, c2.y);
      ctx.stroke();
      ctx.restore();
    }

    // 2. Draw volumetric 3D braided fiber-optic signal bundles (additive glow!)
    ctx.save();
    ctx.globalCompositeOperation = 'lighter';

    // 2a. Left Input Orb -> Slab 0 cyan fan cone
    if (slabs3d.length > 0 && leftOrbPr) {
      for (let i = 0; i < slabs3d[0].entries.length; i++) {
        const dst = slabs3d[0].entries[i];
        const dx = (dst.p3[0] - leftOrb3[0]) * 0.52;
        for (let s = 0; s < 3; s++) {
          const off = (s - 1) * 0.08;
          const c1 = [leftOrb3[0] + dx, leftOrb3[1] + off, leftOrb3[2] - off];
          const c2 = [dst.p3[0] - dx, dst.p3[1] + off * 0.5, dst.p3[2] + off];
          draw3DBezierFiber(ctx, mvp, cw, ch, leftOrb3, c1, c2, dst.p3, '34,211,238', dst.hue.rgb, s === 1 ? 0.42 : 0.16, s === 1 ? 1.55 : 0.85);
        }
        if (state.flowPulse) {
          const t = (pulseT + i * 0.13) % 1, mt = 1 - t;
          const c1 = [leftOrb3[0] + dx, leftOrb3[1], leftOrb3[2]];
          const c2 = [dst.p3[0] - dx, dst.p3[1], dst.p3[2]];
          const sp3 = [
            mt*mt*mt*leftOrb3[0] + 3*mt*mt*t*c1[0] + 3*mt*t*t*c2[0] + t*t*t*dst.p3[0],
            mt*mt*mt*leftOrb3[1] + 3*mt*mt*t*c1[1] + 3*mt*t*t*c2[1] + t*t*t*dst.p3[1],
            mt*mt*mt*leftOrb3[2] + 3*mt*mt*t*c1[2] + 3*mt*t*t*c2[2] + t*t*t*dst.p3[2],
          ];
          const spr = projectFlowPt(mvp, cw, ch, sp3);
          if (spr) {
            const sr = Math.max(2.6, Math.min(7.5, 22 / spr.pw));
            const sg = ctx.createRadialGradient(spr.x, spr.y, 0.4, spr.x, spr.y, sr);
            sg.addColorStop(0, 'rgba(255,255,255,0.95)');
            sg.addColorStop(0.45, 'rgba(34,211,238,0.6)');
            sg.addColorStop(1, 'rgba(34,211,238,0)');
            ctx.fillStyle = sg;
            ctx.beginPath();
            ctx.arc(spr.x, spr.y, sr, 0, Math.PI * 2);
            ctx.fill();
          }
        }
      }
    }

    // 2b. Inter-slab 3D braided AST fibers
    for (let ei = 0; ei < edges.length; ei++) {
      const e = edges[ei];
      const isFocused = focusNode && (e.src.key === focusNode.key || e.dst.key === focusNode.key);
      const dx = Math.max(0.28, (e.dst.p3[0] - e.src.p3[0]) * 0.46);
      const strands = isFocused ? 5 : (e.active ? 4 : 2);
      for (let s = 0; s < strands; s++) {
        const norm = strands === 1 ? 0 : (s / (strands - 1)) - 0.5;
        const spreadY = norm * (e.active ? 0.16 : 0.08);
        const spreadZ = Math.sin((s + ei) * 1.7) * (e.active ? 0.14 : 0.07);
        const c1 = [e.src.p3[0] + dx, e.src.p3[1] + spreadY, e.src.p3[2] + spreadZ];
        const c2 = [e.dst.p3[0] - dx, e.dst.p3[1] - spreadY * 0.7, e.dst.p3[2] - spreadZ];
        const isCore = Math.abs(norm) < 0.2;
        const alpha = isFocused
          ? (isCore ? 0.72 : 0.30)
          : (e.active ? (isCore ? 0.44 : 0.15) : 0.065);
        const lw = isFocused ? (isCore ? 2.2 : 1.1) : (e.active ? (isCore ? 1.45 : 0.8) : 0.7);
        draw3DBezierFiber(ctx, mvp, cw, ch, e.src.p3, c1, c2, e.dst.p3, e.src.hue.rgb, e.dst.hue.rgb, alpha, lw);
      }

      if (e.active && state.flowPulse) {
        const packets = isFocused ? 2 : 1;
        for (let pk = 0; pk < packets; pk++) {
          const t = (pulseT + ei * 0.173 + pk * 0.5) % 1, mt = 1 - t;
          const c1 = [e.src.p3[0] + dx, e.src.p3[1], e.src.p3[2]];
          const c2 = [e.dst.p3[0] - dx, e.dst.p3[1], e.dst.p3[2]];
          const sp3 = [
            mt*mt*mt*e.src.p3[0] + 3*mt*mt*t*c1[0] + 3*mt*t*t*c2[0] + t*t*t*e.dst.p3[0],
            mt*mt*mt*e.src.p3[1] + 3*mt*mt*t*c1[1] + 3*mt*t*t*c2[1] + t*t*t*e.dst.p3[1],
            mt*mt*mt*e.src.p3[2] + 3*mt*mt*t*c1[2] + 3*mt*t*t*c2[2] + t*t*t*e.dst.p3[2],
          ];
          const spr = projectFlowPt(mvp, cw, ch, sp3);
          if (spr) {
            const sr = Math.max(2.8, Math.min(9.5, (isFocused ? 30 : 21) / spr.pw));
            const sg = ctx.createRadialGradient(spr.x, spr.y, 0.4, spr.x, spr.y, sr);
            sg.addColorStop(0, 'rgba(255,255,255,0.96)');
            sg.addColorStop(0.42, 'rgba(' + e.dst.hue.rgb + ',0.68)');
            sg.addColorStop(1, 'rgba(' + e.dst.hue.rgb + ',0)');
            ctx.fillStyle = sg;
            ctx.beginPath();
            ctx.arc(spr.x, spr.y, sr, 0, Math.PI * 2);
            ctx.fill();
          }
        }
      }
    }

    // 2c. Decision Head -> Right Verdict Orb golden convergence cone
    const lastSlab = slabs3d[slabs3d.length - 1];
    if (lastSlab && rightOrbPr) {
      for (let i = 0; i < lastSlab.entries.length; i++) {
        const src = lastSlab.entries[i];
        const dx = (rightOrb3[0] - src.p3[0]) * 0.52;
        for (let s = 0; s < 4; s++) {
          const off = (s - 1.5) * 0.08;
          const c1 = [src.p3[0] + dx, src.p3[1] + off, src.p3[2] - off];
          const c2 = [rightOrb3[0] - dx, rightOrb3[1] + off * 0.4, rightOrb3[2] + off * 0.4];
          draw3DBezierFiber(ctx, mvp, cw, ch, src.p3, c1, c2, rightOrb3, src.hue.rgb, '245,158,11', s === 1 || s === 2 ? 0.48 : 0.18, s === 1 || s === 2 ? 1.6 : 0.9);
        }
        if (state.flowPulse) {
          const t = (pulseT + 0.35 + i * 0.21) % 1, mt = 1 - t;
          const c1 = [src.p3[0] + dx, src.p3[1], src.p3[2]];
          const c2 = [rightOrb3[0] - dx, rightOrb3[1], rightOrb3[2]];
          const sp3 = [
            mt*mt*mt*src.p3[0] + 3*mt*mt*t*c1[0] + 3*mt*t*t*c2[0] + t*t*t*rightOrb3[0],
            mt*mt*mt*src.p3[1] + 3*mt*mt*t*c1[1] + 3*mt*t*t*c2[1] + t*t*t*rightOrb3[1],
            mt*mt*mt*src.p3[2] + 3*mt*mt*t*c1[2] + 3*mt*t*t*c2[2] + t*t*t*rightOrb3[2],
          ];
          const spr = projectFlowPt(mvp, cw, ch, sp3);
          if (spr) {
            const sr = Math.max(3, Math.min(8.5, 25 / spr.pw));
            const sg = ctx.createRadialGradient(spr.x, spr.y, 0.4, spr.x, spr.y, sr);
            sg.addColorStop(0, 'rgba(255,255,255,0.96)');
            sg.addColorStop(0.45, 'rgba(245,158,11,0.72)');
            sg.addColorStop(1, 'rgba(245,158,11,0)');
            ctx.fillStyle = sg;
            ctx.beginPath();
            ctx.arc(spr.x, spr.y, sr, 0, Math.PI * 2);
            ctx.fill();
          }
        }
      }
    }
    ctx.restore();

    // 3. Draw uncluttered 3D slab landmark headers (plus active hovered/pinned slab)
    const midIdx = Math.floor(nCols / 2);
    for (const s of sortedSlabs) {
      const isFocusedSlab = focusNode && focusNode.colIdx === s.ci;
      const isLandmark = s.ci === 0 || s.ci === nCols - 1 || isFocusedSlab || nCols <= 5 || s.ci === midIdx;
      if (!isLandmark) continue;
      const topPr = projectFlowPt(mvp, cw, ch, [s.sx, s.halfH + 0.14, 0]);
      const botPr = projectFlowPt(mvp, cw, ch, [s.sx, -s.halfH - 0.14, 0]);
      if (topPr) {
        ctx.font = (isFocusedSlab ? '700 ' : '600 ') + '10.5px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.fillStyle = isFocusedSlab ? '#ffffff' : s.hue.hex;
        ctx.textAlign = 'center';
        ctx.fillText('● ' + s.col.title, topPr.x, topPr.y);
      }
      if (botPr) {
        ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.fillStyle = '#64748b';
        ctx.textAlign = 'center';
        const sub = (s.ci === midIdx && nCols > 5 && !isFocusedSlab)
          ? (nCols - 2) + ' rule & gate slabs'
          : s.col.subtitle;
        ctx.fillText(sub, botPr.x, botPr.y);
      }
    }

    // 4. Draw depth-sorted glowing 3D node ports
    const sortedPorts = flowHitBoxes.slice().sort((a, b) => b.pw - a.pw);
    for (const n of sortedPorts) {
      if (n.x < -50 || n.x > cw + 50 || n.y < -50 || n.y > ch + 50) continue;
      const isFocus = focusNode && focusNode.key === n.key;
      const depthScale = Math.max(0.65, Math.min(1.55, 4.8 / n.pw));
      const r = (isFocus ? 7.2 : (n.active ? 4.6 : 3.2)) * depthScale;
      const haloR = (isFocus ? 22 : (n.active ? 13 : 7)) * depthScale;
      const halo = ctx.createRadialGradient(n.x, n.y, 0.8, n.x, n.y, haloR);
      halo.addColorStop(0, 'rgba(' + n.hue.rgb + ',' + (n.active ? 0.95 : 0.22) + ')');
      halo.addColorStop(1, 'rgba(' + n.hue.rgb + ',0)');
      ctx.fillStyle = halo;
      ctx.beginPath();
      ctx.arc(n.x, n.y, haloR, 0, Math.PI * 2);
      ctx.fill();

      ctx.fillStyle = isFocus ? '#ffffff' : (n.active ? n.hue.hex : '#334155');
      ctx.beginPath();
      ctx.arc(n.x, n.y, r, 0, Math.PI * 2);
      ctx.fill();

      const showLabel = isFocus || (n.colIdx === nCols - 1 && nCols > 1 && state.topology.columns[nCols - 1].items.length <= 4);
      if (showLabel) {
        ctx.font = (isFocus ? '600 ' : '') + '10.5px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.fillStyle = isFocus ? '#f8fafc' : (n.active ? '#e2e8f0' : '#475569');
        const rightSide = n.colIdx === nCols - 1 && nCols > 1;
        const leftSide = n.colIdx === 0;
        ctx.textAlign = leftSide ? 'right' : 'left';
        const lx = leftSide ? n.x - 10 : n.x + 10;
        let lbl = n.item.label || n.item.id;
        if (n.item.kind === 'node' && state.evalRes && state.evalRes.outputs && state.evalRes.outputs[n.item.id]) {
          const val = formatOutcome(state.evalRes.outputs[n.item.id]).text;
          if (rightSide || isFocus) lbl = n.item.id + ' = ' + val;
        }
        ctx.fillText(lbl, lx, n.y + 3.5);
      }
    }

    // 5. Draw luminous 3D Input Orb (left) and Output Verdict Orb (right) with Neural-Atlas pill boxes
    const drawEndpointOrb = (pr, rgb, hex, tagText, subText) => {
      if (!pr) return;
      const g = ctx.createRadialGradient(pr.x, pr.y, 1, pr.x, pr.y, 32);
      g.addColorStop(0, 'rgba(255,255,255,0.98)');
      g.addColorStop(0.28, 'rgba(' + rgb + ',0.85)');
      g.addColorStop(1, 'rgba(' + rgb + ',0)');
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(pr.x, pr.y, 32, 0, Math.PI * 2);
      ctx.fill();

      ctx.font = '700 11.5px ui-monospace, SFMono-Regular, Menlo, monospace';
      const tw = Math.min(180, Math.max(66, ctx.measureText(tagText).width + 20));
      const bx = pr.x - tw / 2, by = pr.y + 18;
      ctx.fillStyle = 'rgba(7, 13, 27, 0.88)';
      ctx.strokeStyle = 'rgba(' + rgb + ',0.68)';
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      if (typeof ctx.roundRect === 'function') ctx.roundRect(bx, by, tw, 24, 6);
      else ctx.rect(bx, by, tw, 24);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = hex;
      ctx.textAlign = 'center';
      ctx.fillText(tagText.length > 22 ? tagText.slice(0, 20) + '…' : tagText, pr.x, by + 16);
      ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace';
      ctx.fillStyle = '#64748b';
      ctx.fillText(subText, pr.x, by + 37);
    };

    const curRec = state.scrubberMode === 'records' && state.records[state.recordIdx];
    const inTag = (curRec && curRec.id) ? curRec.id : (state.sweepAxis ? state.sweepAxis + '=' + (state.params[state.sweepAxis] || '') : 'state');
    drawEndpointOrb(leftOrbPr, '34,211,238', '#67e8f9', inTag, 'Input state');

    const primOut = state.evalRes && state.evalRes.outputs && (state.evalRes.outputs[state.primaryOutput] || Object.values(state.evalRes.outputs)[0]);
    const primFmt = formatOutcome(primOut);
    const outRgb = primFmt.status === 'determined' ? '245,158,11' : '244,63,94';
    const outHex = primFmt.status === 'determined' ? '#fcd34d' : '#fda4af';
    drawEndpointOrb(rightOrbPr, outRgb, outHex, primFmt.text, state.primaryOutput || 'Decision');

    // 6. Crisp leader line from focused 3D node to glass callout card
    const calloutPos = updateFlowCallout(focusNode, cw, ch);
    if (focusNode && calloutPos) {
      ctx.save();
      ctx.strokeStyle = 'rgba(34, 211, 238, 0.72)';
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(focusNode.x, focusNode.y);
      ctx.lineTo(calloutPos.anchorX, calloutPos.anchorY);
      ctx.stroke();
      ctx.restore();
    }
  }

  function updateFlowCallout(node, cw, ch) {
    const el = document.getElementById('flow-callout');
    if (!node) {
      el.classList.add('hidden');
      return null;
    }
    el.classList.remove('hidden');
    let eyebrow = 'INPUT SIGNAL';
    let desc = '';
    let metric = '';

    if (node.item.kind === 'gate') {
      eyebrow = 'BRANCH GATE · ' + String(node.item.op || 'gate').toUpperCase();
      desc = node.item.description || 'AST decision gate inside ' + node.item.parentNode + '.';
      metric = 'Status: ' + (node.active ? 'ACTIVE (fired on current state)' : 'dormant / bypassed') + ' · parent: ' + node.item.parentNode;
    } else if (node.item.kind === 'node') {
      eyebrow = 'RULE VIEW · ' + String(node.item.op).toUpperCase();
      desc = node.item.description || 'Exact piecewise formula node in graphula/v1 DAG.';
      const out = state.evalRes && state.evalRes.outputs && state.evalRes.outputs[node.item.id];
      const fmt = formatOutcome(out);
      const cite = (node.item.citations || []).join(', ');
      metric = 'Exact value: ' + fmt.text + (cite ? ' · ' + cite : '');
    } else if (node.item.kind === 'param') {
      eyebrow = 'NUMERIC PARAMETER';
      const p = node.item.def;
      desc = 'Exact i128 rational parameter' + (p.min !== undefined ? ' bounded in [' + p.min + ', ' + p.max + ']' : '') + '.';
      const cur = state.params[node.item.id];
      metric = 'Current: ' + (cur === null ? 'missing (unresolved)' : cur) + (p.unit ? ' ' + p.unit : '');
    } else {
      eyebrow = node.item.kind === 'set_circ' ? 'SET CIRCUMSTANCE (kind:set)' : 'SCALAR CIRCUMSTANCE';
      const c = node.item.def;
      desc = 'Universe: [' + (c.values || []).join(', ') + ']';
      const cur = state.circumstances[node.item.id];
      metric = 'Current: ' + (Array.isArray(cur) ? '{' + cur.join(', ') + '}' : (cur === null ? 'missing' : String(cur)));
    }

    el.innerHTML =
      '<div class="callout-eyebrow">' + esc(eyebrow) + '</div>' +
      '<div class="callout-title">' + esc(node.item.label || node.item.id) + '</div>' +
      '<div class="callout-desc">' + esc(desc) + '</div>' +
      '<div class="callout-metric">' + esc(metric) + '</div>';

    const left = Math.min(Math.max(14, node.x + 24), Math.max(14, cw - 286));
    const top = Math.min(Math.max(14, node.y - 68), Math.max(14, ch - 165));
    el.style.left = left + 'px';
    el.style.top = top + 'px';
    return { anchorX: left > node.x ? left : left + 270, anchorY: top + 32 };
  }

  // --- View 2: Live WebGL2 3D Engine (with 2D Canvas Fallback) ---
  let glCtx = null;
  let glProgs = null;

  function hexToRgba(hex, a) {
    const v = parseInt(hex.replace('#', ''), 16);
    return [((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255, a];
  }
  function toWorld(p) { return [p[0], p[2] * state.zScale, -p[1]]; }

  function matMul(a, b) {
    const out = new Float32Array(16);
    for (let c = 0; c < 4; c++) {
      for (let r = 0; r < 4; r++) {
        out[c * 4 + r] =
          a[r] * b[c * 4] +
          a[4 + r] * b[c * 4 + 1] +
          a[8 + r] * b[c * 4 + 2] +
          a[12 + r] * b[c * 4 + 3];
      }
    }
    return out;
  }
  function perspective(fov, aspect, near, far) {
    const f = 1 / Math.tan(fov / 2);
    const nf = 1 / (near - far);
    return new Float32Array([
      f / aspect, 0, 0, 0,
      0, f, 0, 0,
      0, 0, (far + near) * nf, -1,
      0, 0, 2 * far * near * nf, 0,
    ]);
  }
  function lookAt(eye, target, up) {
    let zx = eye[0] - target[0], zy = eye[1] - target[1], zz = eye[2] - target[2];
    const zl = Math.hypot(zx, zy, zz) || 1;
    zx /= zl; zy /= zl; zz /= zl;
    let xx = up[1] * zz - up[2] * zy;
    let xy = up[2] * zx - up[0] * zz;
    let xz = up[0] * zy - up[1] * zx;
    const xl = Math.hypot(xx, xy, xz) || 1;
    xx /= xl; xy /= xl; xz /= xl;
    const yx = zy * xz - zz * xy;
    const yy = zz * xx - zx * xz;
    const yz = zx * xy - zy * xx;
    return new Float32Array([
      xx, yx, zx, 0,
      xy, yy, zy, 0,
      xz, yz, zz, 0,
      -(xx * eye[0] + xy * eye[1] + xz * eye[2]),
      -(yx * eye[0] + yy * eye[1] + yz * eye[2]),
      -(zx * eye[0] + zy * eye[1] + zz * eye[2]),
      1,
    ]);
  }
  function currentMVP(w, h) {
    const cam = state.cam;
    const cp = Math.cos(cam.pitch), sp = Math.sin(cam.pitch);
    const cy = Math.cos(cam.yaw), sy = Math.sin(cam.yaw);
    const tx = cam.panX, ty = 0.34 * state.zScale + cam.panY, tz = 0;
    const eye = [tx + cam.dist * cp * sy, ty + cam.dist * sp, tz + cam.dist * cp * cy];
    return { mvp: matMul(perspective(Math.PI / 4, Math.max(w, 1) / Math.max(h, 1), 0.1, 40), lookAt(eye, [tx, ty, tz], [0, 1, 0])), eye };
  }
  function projectPt(mvp, w, h, p3) {
    const x = mvp[0]*p3[0] + mvp[4]*p3[1] + mvp[8]*p3[2] + mvp[12];
    const y = mvp[1]*p3[0] + mvp[5]*p3[1] + mvp[9]*p3[2] + mvp[13];
    const z = mvp[2]*p3[0] + mvp[6]*p3[1] + mvp[10]*p3[2] + mvp[14];
    const pw = mvp[3]*p3[0] + mvp[7]*p3[1] + mvp[11]*p3[2] + mvp[15];
    if (pw <= 0.0001) return null;
    return [((x / pw) * 0.5 + 0.5) * w, (1 - ((y / pw) * 0.5 + 0.5)) * h, z / pw];
  }
  function pointInPoly2D(px, py, poly) {
    let inside = false;
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
      const xi = poly[i][0], yi = poly[i][1];
      const xj = poly[j][0], yj = poly[j][1];
      if (((yi > py) !== (yj > py)) && (px < ((xj - xi) * (py - yi)) / ((yj - yi) || 1e-9) + xi)) {
        inside = !inside;
      }
    }
    return inside;
  }

  function initWebGL() {
    let canvas = document.getElementById('gl-canvas');
    const pill = document.getElementById('gl-renderer-pill');
    const gl = canvas.getContext('webgl2', { antialias: true, alpha: true });
    if (!gl) {
      pill.textContent = 'Canvas 2D Fallback · Exact Geometry';
      return;
    }
    try {
      const vsLit = `#version 300 es
        in vec3 aPos; in vec3 aNorm; in vec4 aCol;
        uniform mat4 uMVP;
        out vec3 vNorm; out vec4 vCol; out vec3 vPos;
        void main() { vNorm = aNorm; vCol = aCol; vPos = aPos; gl_Position = uMVP * vec4(aPos, 1.0); }`;
      const fsLit = `#version 300 es
        precision mediump float;
        in vec3 vNorm; in vec4 vCol; in vec3 vPos;
        uniform vec3 uEye;
        out vec4 outColor;
        void main() {
          vec3 n = normalize(vNorm);
          vec3 l1 = normalize(vec3(0.55, 0.95, 0.45));
          vec3 l2 = normalize(vec3(-0.65, 0.40, -0.55));
          float d1 = max(dot(n, l1), 0.0);
          float d2 = max(dot(n, l2), 0.0);
          vec3 v = normalize(uEye - vPos);
          float ndv = clamp(dot(n, v), 0.0, 1.0);
          float rim = pow(1.0 - ndv, 2.5) * 0.34;
          vec3 hSum = l1 + v;
          float hLen = length(hSum);
          float spec = hLen > 0.001 ? pow(clamp(dot(n, hSum / hLen), 0.0, 1.0), 32.0) * 0.30 : 0.0;
          float ao = 0.66 + 0.34 * smoothstep(0.0, 0.55, max(vPos.y, 0.0));
          vec3 lit = vCol.rgb * ao * (0.40 + 0.58 * d1 + 0.24 * d2) + vec3(0.13, 0.80, 0.95) * rim + vec3(0.88, 0.95, 1.0) * spec;
          outColor = vec4(lit, vCol.a);
        }`;
      const vsLine = `#version 300 es
        in vec3 aPos; in vec4 aCol;
        uniform mat4 uMVP; out vec4 vCol;
        void main() { vCol = aCol; gl_Position = uMVP * vec4(aPos, 1.0); }`;
      const fsLine = `#version 300 es
        precision mediump float; in vec4 vCol; out vec4 outColor;
        void main() { outColor = vCol; }`;

      const compile = (type, src) => {
        const s = gl.createShader(type);
        gl.shaderSource(s, src);
        gl.compileShader(s);
        if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
        return s;
      };
      const link = (vs, fs) => {
        const p = gl.createProgram();
        gl.attachShader(p, compile(gl.VERTEX_SHADER, vs));
        gl.attachShader(p, compile(gl.FRAGMENT_SHADER, fs));
        gl.linkProgram(p);
        if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
        return p;
      };
      glProgs = {
        lit: link(vsLit, fsLit),
        line: link(vsLine, fsLine),
        bTriP: gl.createBuffer(),
        bTriN: gl.createBuffer(),
        bTriC: gl.createBuffer(),
        bLineP: gl.createBuffer(),
        bLineC: gl.createBuffer(),
      };
      glCtx = gl;
      pill.textContent = 'WebGL2 · Live WASM Polytopes';
    } catch (_glErr) {
      const fresh = canvas.cloneNode(false);
      if (canvas.parentNode) canvas.parentNode.replaceChild(fresh, canvas);
      canvas = fresh;
      glCtx = null;
      glProgs = null;
      pill.textContent = 'Canvas 2D Fallback · Exact Geometry';
    }
  }

  function pushLitTri(triPos, triNorm, triCol, a, b, c, col) {
    const ux = b[0] - a[0], uy = b[1] - a[1], uz = b[2] - a[2];
    const vx = c[0] - a[0], vy = c[1] - a[1], vz = c[2] - a[2];
    let nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
    const nl = Math.hypot(nx, ny, nz) || 1;
    nx /= nl; ny /= nl; nz /= nl;
    triPos.push(...a, ...b, ...c);
    triNorm.push(nx, ny, nz, nx, ny, nz, nx, ny, nz);
    triCol.push(...col, ...col, ...col);
  }

  function buildSceneBuffers(scene) {
    const triPos = [], triNorm = [], triCol = [];
    const linePos = [], lineCol = [];
    const zTop = Math.max(1.15, state.zScale * 1.08);

    // Sculpted obsidian 3D stage plinth beneath the exact plane (y in [-0.08, -0.004])
    const ps = 1.06, py0 = -0.08, py1 = -0.004;
    const plinthTop = [0.05, 0.09, 0.17, 0.96];
    const plinthSide = [0.03, 0.06, 0.12, 0.98];
    const pt = [[-ps, py1, -ps], [ps, py1, -ps], [ps, py1, ps], [-ps, py1, ps]];
    const pb = [[-ps, py0, -ps], [ps, py0, -ps], [ps, py0, ps], [-ps, py0, ps]];
    triPos.push(...pt[0], ...pt[2], ...pt[1], ...pt[0], ...pt[3], ...pt[2]);
    for (let k = 0; k < 6; k++) { triNorm.push(0, 1, 0); triCol.push(...plinthTop); }
    const pNorms = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
    for (let i = 0; i < 4; i++) {
      const j = (i + 1) % 4;
      triPos.push(...pb[i], ...pt[j], ...pb[j], ...pb[i], ...pt[i], ...pt[j]);
      for (let k = 0; k < 6; k++) { triNorm.push(...pNorms[i]); triCol.push(...plinthSide); }
      linePos.push(...pt[i], ...pt[j]);
      lineCol.push(0.18, 0.44, 0.68, 0.65, 0.18, 0.44, 0.68, 0.65);
    }

    const gridCol = [0.16, 0.30, 0.48, 0.60];
    for (let k = -4; k <= 4; k++) {
      const t = k / 4;
      linePos.push(-1, 0.001, t, 1, 0.001, t, t, 0.001, -1, t, 0.001, 1);
      lineCol.push(...gridCol, ...gridCol, ...gridCol, ...gridCol);
    }
    // Luminous 3D Axis guides: X cyan, Y violet, Z amber (scaled with zScale)
    linePos.push(-1.08, 0.002, 1.06, 1.12, 0.002, 1.06);
    lineCol.push(0.13, 0.83, 0.93, 0.98, 0.13, 0.83, 0.93, 0.98);
    linePos.push(-1.06, 0.002, 1.08, -1.06, 0.002, -1.12);
    lineCol.push(0.65, 0.55, 0.98, 0.98, 0.65, 0.55, 0.98, 0.98);
    linePos.push(-1.06, 0.002, 1.06, -1.06, zTop, 1.06);
    lineCol.push(0.96, 0.62, 0.04, 0.98, 0.96, 0.62, 0.04, 0.98);
    for (let t = 1; t <= 4; t++) {
      const ty = (t / 4) * state.zScale;
      linePos.push(-1.06, ty, 1.06, -1.01, ty, 1.06);
      lineCol.push(0.96, 0.62, 0.04, 0.65, 0.96, 0.62, 0.04, 0.65);
    }

    if (scene && Array.isArray(scene.cells)) {
      for (let ci = 0; ci < scene.cells.length; ci++) {
        const c = scene.cells[ci];
        const isSel = ci === state.selectedCellIdx;
        const isHov = ci === state.hoveredCellIdx;
        const alpha = c.role === 'infeasible' ? 0.56 : (isSel ? 0.96 : (isHov ? 0.92 : 0.84));
        const col = hexToRgba(c.color, alpha);
        const wall = [col[0] * 0.68, col[1] * 0.68, col[2] * 0.80, alpha * 0.94];
        const top = c.pts.map(toWorld);
        const n = top.length;
        if (n < 3) continue;

        const p0 = top[0];
        for (let i = 1; i + 1 < n; i++) {
          const p1 = top[i], p2 = top[i + 1];
          const ux = p1[0] - p0[0], uy = p1[1] - p0[1], uz = p1[2] - p0[2];
          const vx = p2[0] - p0[0], vy = p2[1] - p0[1], vz = p2[2] - p0[2];
          let nx = uy * vz - uz * vy, ny = uz * vx - ux * vz, nz = ux * vy - uy * vx;
          if (ny < 0) { nx = -nx; ny = -ny; nz = -nz; }
          const nl = Math.hypot(nx, ny, nz) || 1;
          nx /= nl; ny /= nl; nz /= nl;
          triPos.push(...p0, ...p1, ...p2);
          triNorm.push(nx, ny, nz, nx, ny, nz, nx, ny, nz);
          triCol.push(...col, ...col, ...col);
        }

        const edgeCol = isSel
          ? [1, 1, 1, 1]
          : (c.role === 'optimal' || c.role === 'plateau'
            ? [0.98, 0.80, 0.08, 0.98]
            : (c.role === 'pareto' ? [0.75, 0.58, 0.99, 0.92] : [0.32, 0.82, 0.96, 0.58]));

        for (let i = 0; i < n; i++) {
          const a = top[i], b = top[(i + 1) % n];
          const a0 = [a[0], 0, a[2]], b0 = [b[0], 0, b[2]];
          const dx = b[0] - a[0], dz = b[2] - a[2];
          // Outward side-wall normal for CCW (x, y) mapped via [x, z, -y] (CW in XZ).
          const nl = Math.hypot(-dz, dx) || 1;
          const nx = -dz / nl, nz = dx / nl;
          triPos.push(...a0, ...b0, ...b, ...a0, ...b, ...a);
          for (let k = 0; k < 6; k++) {
            triNorm.push(nx, 0.05, nz);
            triCol.push(...wall);
          }
          if (state.showWire || isSel || isHov || c.role === 'optimal' || c.role === 'plateau') {
            linePos.push(...a, ...b, ...a0, ...a);
            lineCol.push(...edgeCol, ...edgeCol, edgeCol[0]*0.55, edgeCol[1]*0.55, edgeCol[2]*0.55, edgeCol[3]*0.55, edgeCol[0]*0.55, edgeCol[1]*0.55, edgeCol[2]*0.55, edgeCol[3]*0.55);
          }
        }
      }

      if (scene.marginBox) {
        const mb = scene.marginBox;
        const y = mb.z + 0.015;
        const cs = [
          toWorld([mb.x0, mb.y0, y]), toWorld([mb.x1, mb.y0, y]),
          toWorld([mb.x1, mb.y1, y]), toWorld([mb.x0, mb.y1, y]),
        ];
        const mc = [0.22, 0.88, 1.0, 1.0];
        for (let i = 0; i < 4; i++) {
          linePos.push(...cs[i], ...cs[(i + 1) % 4]);
          lineCol.push(...mc, ...mc);
        }
      }

      // True 3D Volumetric Octahedral Crystal Beacons + Vertical Light Shafts
      for (const b of scene.beacons || []) {
        const w = toWorld(b.pos);
        const shaftH = 0.42;
        const cy = w[1] + shaftH;
        const cr = 0.055, ch = 0.085;
        const c = hexToRgba(b.color, 0.96);
        const topV = [w[0], cy + ch, w[2]];
        const botV = [w[0], cy - ch, w[2]];
        const ring = [
          [w[0] + cr, cy, w[2]],
          [w[0], cy, w[2] + cr],
          [w[0] - cr, cy, w[2]],
          [w[0], cy, w[2] - cr],
        ];
        for (let s = 0; s < 4; s++) {
          const r0 = ring[s], r1 = ring[(s + 1) % 4];
          // ring traverses CW from +Y (+X -> +Z -> -X -> -Z), so (topV, r1, r0) and (botV, r0, r1) yield outward normals.
          pushLitTri(triPos, triNorm, triCol, topV, r1, r0, c);
          pushLitTri(triPos, triNorm, triCol, botV, r0, r1, [c[0]*0.75, c[1]*0.75, c[2]*0.75, c[3]]);
        }
        // Luminous vertical beacon stem + roof target ring
        linePos.push(w[0], w[1], w[2], w[0], cy - ch, w[2]);
        lineCol.push(...c, 1, 1, 1, 1);
        const segs = 18, rr = 0.065;
        for (let s = 0; s < segs; s++) {
          const a0 = (s / segs) * Math.PI * 2;
          const a1 = ((s + 1) / segs) * Math.PI * 2;
          linePos.push(w[0] + Math.cos(a0)*rr, w[1] + 0.012, w[2] + Math.sin(a0)*rr, w[0] + Math.cos(a1)*rr, w[1] + 0.012, w[2] + Math.sin(a1)*rr);
          lineCol.push(...c, ...c);
        }
      }

      // True 3D Extruded Parabolic Flip Arch Ribbon
      if (scene.flipArc) {
        const p0 = toWorld(scene.flipArc.from);
        const p1 = toWorld(scene.flipArc.to);
        const peak = Math.max(p0[1], p1[1]) + 0.56;
        const steps = 28;
        const dx = p1[0] - p0[0], dz = p1[2] - p0[2];
        const plen = Math.hypot(dx, dz) || 1;
        const px = (-dz / plen) * 0.022, pz = (dx / plen) * 0.022;
        const q = (t) => [
          p0[0] + dx * t,
          (1 - t)*(1 - t)*p0[1] + 2*(1 - t)*t*peak + t*t*p1[1],
          p0[2] + dz * t,
        ];
        for (let s = 0; s < steps; s++) {
          const t0 = s / steps, t1 = (s + 1) / steps;
          const a = q(t0), b = q(t1);
          const colA = [0.13 + 0.83*t0, 0.83 - 0.21*t0, 0.93 - 0.89*t0, 0.92];
          const colB = [0.13 + 0.83*t1, 0.83 - 0.21*t1, 0.93 - 0.89*t1, 0.92];
          const aL = [a[0] - px, a[1], a[2] - pz], aR = [a[0] + px, a[1], a[2] + pz];
          const bL = [b[0] - px, b[1], b[2] - pz], bR = [b[0] + px, b[1], b[2] + pz];
          // Outward upward-facing normals (+Y) along the ribbon top surface.
          pushLitTri(triPos, triNorm, triCol, aL, bR, bL, colA);
          pushLitTri(triPos, triNorm, triCol, aL, aR, bR, colB);
          linePos.push(...a, ...b);
          lineCol.push(...colA, ...colB);
        }
      }
    }

    return {
      triPos: new Float32Array(triPos),
      triNorm: new Float32Array(triNorm),
      triCol: new Float32Array(triCol),
      linePos: new Float32Array(linePos),
      lineCol: new Float32Array(lineCol),
    };
  }

  function updateGLAxisLabels(mvp, cssW, cssH) {
    const host = document.getElementById('gl-axis-labels');
    if (!host) return;
    if (!state.scene3d) {
      host.innerHTML = '';
      return;
    }
    const zTop = Math.max(1.15, state.zScale * 1.08) + 0.08;
    const pts = [
      { cls: 'ax-x', text: 'X · ' + state.scene3d.axisX, p: projectPt(mvp, cssW, cssH, [1.18, 0.02, 1.08]) },
      { cls: 'ax-y', text: 'Y · ' + state.scene3d.axisY, p: projectPt(mvp, cssW, cssH, [-1.08, 0.02, -1.18]) },
      { cls: 'ax-z', text: 'Z · ' + state.scene3d.axisZ, p: projectPt(mvp, cssW, cssH, [-1.06, zTop, 1.06]) },
    ];
    host.innerHTML = pts
      .filter((item) => item.p && item.p[0] > 10 && item.p[0] < cssW - 10 && item.p[1] > 10 && item.p[1] < cssH - 10)
      .map((item) =>
        '<div class="gl-axis-tag ' + item.cls + '" style="left:' + item.p[0].toFixed(1) + 'px;top:' + item.p[1].toFixed(1) + 'px">' + esc(item.text) + '</div>'
      ).join('');
  }

  function redrawWebGL() {
    const canvas = document.getElementById('gl-canvas');
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (rect.width < 10 || rect.height < 10) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(Math.round(rect.width * dpr), 1);
    const h = Math.max(Math.round(rect.height * dpr), 1);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }

    const { mvp, eye } = currentMVP(w, h);
    if (glCtx && glProgs) {
      const gl = glCtx;
      gl.viewport(0, 0, w, h);
      gl.clearColor(0.02, 0.032, 0.068, 1.0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);

      const geom = buildSceneBuffers(state.scene3d);
      if (geom.triPos.length > 0) {
        gl.useProgram(glProgs.lit);
        gl.uniformMatrix4fv(gl.getUniformLocation(glProgs.lit, 'uMVP'), false, mvp);
        gl.uniform3fv(gl.getUniformLocation(glProgs.lit, 'uEye'), new Float32Array(eye));

        const bindAttr = (prog, name, buf, data, size) => {
          const loc = gl.getAttribLocation(prog, name);
          gl.bindBuffer(gl.ARRAY_BUFFER, buf);
          gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(loc);
          gl.vertexAttribPointer(loc, size, gl.FLOAT, false, 0, 0);
        };
        bindAttr(glProgs.lit, 'aPos', glProgs.bTriP, geom.triPos, 3);
        bindAttr(glProgs.lit, 'aNorm', glProgs.bTriN, geom.triNorm, 3);
        bindAttr(glProgs.lit, 'aCol', glProgs.bTriC, geom.triCol, 4);
        gl.drawArrays(gl.TRIANGLES, 0, geom.triPos.length / 3);
      }
      if (geom.linePos.length > 0) {
        gl.useProgram(glProgs.line);
        gl.uniformMatrix4fv(gl.getUniformLocation(glProgs.line, 'uMVP'), false, mvp);
        const bindLine = (name, buf, data, size) => {
          const loc = gl.getAttribLocation(glProgs.line, name);
          gl.bindBuffer(gl.ARRAY_BUFFER, buf);
          gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
          gl.enableVertexAttribArray(loc);
          gl.vertexAttribPointer(loc, size, gl.FLOAT, false, 0, 0);
        };
        bindLine('aPos', glProgs.bLineP, geom.linePos, 3);
        bindLine('aCol', glProgs.bLineC, geom.lineCol, 4);
        gl.drawArrays(gl.LINES, 0, geom.linePos.length / 3);
      }
    } else {
      // 2D Canvas fallback
      const ctx = canvas.getContext('2d');
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = '#050811';
      ctx.fillRect(0, 0, w, h);
      if (!state.scene3d) {
        updateGLAxisLabels(mvp, rect.width, rect.height);
        return;
      }
      const faces = [];
      for (let i = 0; i < state.scene3d.cells.length; i++) {
        const c = state.scene3d.cells[i];
        const pts = c.pts.map((p) => projectPt(mvp, w, h, toWorld(p))).filter(Boolean);
        if (pts.length < 3) continue;
        faces.push({ i, c, pts, depth: pts.reduce((s, p) => s + p[2], 0) / pts.length });
      }
      faces.sort((a, b) => b.depth - a.depth);
      for (const f of faces) {
        ctx.beginPath();
        ctx.moveTo(f.pts[0][0], f.pts[0][1]);
        for (let k = 1; k < f.pts.length; k++) ctx.lineTo(f.pts[k][0], f.pts[k][1]);
        ctx.closePath();
        ctx.fillStyle = f.c.color;
        ctx.globalAlpha = f.i === state.selectedCellIdx ? 0.92 : 0.72;
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.strokeStyle = f.i === state.selectedCellIdx ? '#ffffff' : '#38bdf8';
        ctx.lineWidth = f.i === state.selectedCellIdx ? 2.4 * dpr : 1 * dpr;
      ctx.stroke();
      }
    }
    updateGLAxisLabels(mvp, rect.width, rect.height);
  }

  function pickCell3D(clientX, clientY) {
    if (!state.scene3d) return -1;
    const canvas = document.getElementById('gl-canvas');
    const rect = canvas.getBoundingClientRect();
    const mx = clientX - rect.left, my = clientY - rect.top;
    const { mvp } = currentMVP(rect.width, rect.height);
    let best = -1, bestZ = Infinity;
    for (let i = 0; i < state.scene3d.cells.length; i++) {
      const pts = state.scene3d.cells[i].pts.map((p) => projectPt(mvp, rect.width, rect.height, toWorld(p)));
      if (pts.some((p) => !p) || pts.length < 3) continue;
      const avgZ = pts.reduce((s, p) => s + p[2], 0) / pts.length;
      if (avgZ < bestZ && pointInPoly2D(mx, my, pts)) {
        bestZ = avgZ;
        best = i;
      }
    }
    return best;
  }

  // --- View 3: Live Cadence Compare (Traditional Grid / Page-Skip vs Graphula Exact Wall-Walk) ---
  function findCellAtNorm2D(cells, x, y) {
    for (let i = 0; i < cells.length; i++) {
      const poly = cells[i].pts;
      if (poly && poly.length >= 3 && pointInPoly2D(x, y, poly)) return i;
    }
    return -1;
  }

  function buildCadencePlan(scene) {
    if (!scene || !Array.isArray(scene.cells) || scene.cells.length === 0) return null;
    const cells = scene.cells;
    const nCells = cells.length;
    const recMult = scene.mode === 'tune2d' ? Math.max(1, state.records.length) : 1;

    // 1. Extract real interior hyperplane walls & exact dual-graph shared borders from WASM polygons
    const eps = 2e-3;
    const onBox = (a, b) =>
      (Math.abs(a[0] + 1) < eps && Math.abs(b[0] + 1) < eps) ||
      (Math.abs(a[0] - 1) < eps && Math.abs(b[0] - 1) < eps) ||
      (Math.abs(a[1] + 1) < eps && Math.abs(b[1] + 1) < eps) ||
      (Math.abs(a[1] - 1) < eps && Math.abs(b[1] - 1) < eps);
    const ptNear = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1]) < 4e-3;

    const adj = Array.from({ length: nCells }, () => []);
    const sharedWalls = [];
    const seenPair = new Set();
    const cellEdges = cells.map((c) => {
      const es = [];
      const pts = c.pts || [];
      for (let k = 0; k < pts.length; k++) {
        const a = pts[k], b = pts[(k + 1) % pts.length];
        if (!onBox(a, b)) es.push([a, b]);
      }
      return es;
    });

    for (let i = 0; i < nCells; i++) {
      for (let j = i + 1; j < nCells; j++) {
        let matched = null;
        for (const e1 of cellEdges[i]) {
          for (const e2 of cellEdges[j]) {
            if ((ptNear(e1[0], e2[1]) && ptNear(e1[1], e2[0])) || (ptNear(e1[0], e2[0]) && ptNear(e1[1], e2[1]))) {
              matched = e1;
              break;
            }
          }
          if (matched) break;
        }
        if (matched && !seenPair.has(i + ':' + j)) {
          seenPair.add(i + ':' + j);
          const wall = {
            u: i,
            v: j,
            a: [matched[0][0], matched[0][1]],
            b: [matched[1][0], matched[1][1]],
            mid: [(matched[0][0] + matched[1][0]) * 0.5, (matched[0][1] + matched[1][1]) * 0.5],
          };
          sharedWalls.push(wall);
          adj[i].push({ to: j, wall });
          adj[j].push({ to: i, wall });
        }
      }
    }

    // BFS dual-graph spanning walk across shared borders (pure O(1) wall crossings!)
    const visited = new Set();
    const walkSteps = [];
    const startIdx = 0;
    const runBfsFrom = (root) => {
      const q = [root];
      visited.add(root);
      walkSteps.push({ from: -1, to: root, wall: null });
      while (q.length > 0) {
        const cur = q.shift();
        for (const nb of adj[cur]) {
          if (!visited.has(nb.to)) {
            visited.add(nb.to);
            walkSteps.push({ from: cur, to: nb.to, wall: nb.wall });
            q.push(nb.to);
          }
        }
      }
    };
    runBfsFrom(startIdx);
    for (let i = 0; i < nCells; i++) {
      if (!visited.has(i)) runBfsFrom(i);
    }

    // 2. Build real traditional probes (Page-Skip Stride, Grid 16x16, or Dense 40x40)
    const mode = state.cadenceMode || 'skip';
    const probes = [];
    const skipArcs = [];
    const seenCells = new Set();

    if (mode === 'skip') {
      // Coarse 8x8 stride probes; skip interiors whenever adjacent endpoints hit the same cell!
      const N = 8;
      const gridCell = [];
      for (let r = 0; r < N; r++) {
        const row = [];
        const y = -0.92 + (r / (N - 1)) * 1.84;
        for (let c = 0; c < N; c++) {
          const x = -0.92 + (c / (N - 1)) * 1.84;
          const ci = findCellAtNorm2D(cells, x, y);
          const firstHit = ci >= 0 && !seenCells.has(ci);
          if (ci >= 0) seenCells.add(ci);
          probes.push({ x, y, cell: ci, redundant: ci >= 0 && !firstHit, kind: 'stride' });
          row.push({ x, y, cell: ci });

          if (c > 0) {
            const prev = row[c - 1];
            if (prev.cell === ci && ci >= 0) {
              // Page-skip assumes nothing sits between prev and cur — check if it jumped over another cell!
              let jumped = -1;
              for (let s = 1; s <= 5; s++) {
                const t = s / 6;
                const midC = findCellAtNorm2D(cells, prev.x + (x - prev.x) * t, y);
                if (midC >= 0 && midC !== ci) { jumped = midC; break; }
              }
              skipArcs.push({ a: [prev.x, prev.y], b: [x, y], probeIdx: probes.length - 1, jumped });
            } else if (prev.cell !== ci) {
              // Adaptive local refinement probe on detected edge change
              const mx = (prev.x + x) * 0.5;
              const mc = findCellAtNorm2D(cells, mx, y);
              const mf = mc >= 0 && !seenCells.has(mc);
              if (mc >= 0) seenCells.add(mc);
              probes.push({ x: mx, y, cell: mc, redundant: mc >= 0 && !mf, kind: 'refine' });
            }
          }
        }
        gridCell.push(row);
        if (r > 0) {
          for (let c = 0; c < N; c++) {
            const up = gridCell[r - 1][c];
            const cur = row[c];
            if (up.cell === cur.cell && cur.cell >= 0) {
              let jumped = -1;
              for (let s = 1; s <= 5; s++) {
                const t = s / 6;
                const midC = findCellAtNorm2D(cells, cur.x, up.y + (cur.y - up.y) * t);
                if (midC >= 0 && midC !== cur.cell) { jumped = midC; break; }
              }
              if (jumped >= 0) {
                skipArcs.push({ a: [up.x, up.y], b: [cur.x, cur.y], probeIdx: probes.length - 1, jumped });
              }
            }
          }
        }
      }
    } else {
      const N = mode === 'dense' ? 40 : 16;
      for (let r = 0; r < N; r++) {
        const y = -0.96 + (r / (N - 1)) * 1.92;
        for (let c = 0; c < N; c++) {
          const x = -0.96 + (c / (N - 1)) * 1.92;
          const ci = findCellAtNorm2D(cells, x, y);
          const firstHit = ci >= 0 && !seenCells.has(ci);
          if (ci >= 0) seenCells.add(ci);
          probes.push({ x, y, cell: ci, redundant: ci >= 0 && !firstHit, kind: 'grid' });
        }
      }
    }

    const missedCells = new Set();
    for (let i = 0; i < nCells; i++) {
      if (!seenCells.has(i)) missedCells.add(i);
    }

    const inSubsetProbes = probes.filter((p) => p.cell >= 0).length;
    const totalRedundant = probes.filter((p) => p.redundant).length;
    const totalJumpedSpans = skipArcs.filter((a) => a.jumped >= 0).length;

    return {
      mode,
      scene,
      cells,
      nCells,
      recMult,
      sharedWalls,
      walkSteps,
      probes,
      skipArcs,
      missedCells,
      hitTotal: seenCells.size,
      totalEvals: probes.length * recMult,
      inSubsetProbes,
      totalRedundant,
      totalJumpedSpans,
      cellsListed: scene.cellsListed !== false,
    };
  }

  function cadenceProject(x, y, z, cw, ch, tilt) {
    if (!tilt) {
      const pad = 26;
      const side = Math.min(cw - pad * 2, ch - pad * 2);
      const ox = (cw - side) * 0.5, oy = (ch - side) * 0.5;
      return [ox + ((x + 1) * 0.5) * side, oy + ((1 - y) * 0.5) * side];
    }
    const camDist = 3.55, yaw = -0.38, pitch = 0.78;
    const cp = Math.cos(pitch), sp = Math.sin(pitch);
    const cy = Math.cos(yaw), sy = Math.sin(yaw);
    const eye = [camDist * cp * sy, 0.14 + camDist * sp, camDist * cp * cy];
    const mvp = matMul(perspective(Math.PI / 4.2, Math.max(cw, 1) / Math.max(ch, 1), 0.1, 40), lookAt(eye, [0, 0.12, 0], [0, 1, 0]));
    const pr = projectPt(mvp, cw, ch, [x, z, -y]);
    return pr ? [pr[0], pr[1]] : null;
  }

  function drawCadenceCompare() {
    const plan = state.cadencePlan || (state.cadencePlan = buildCadencePlan(state.scene3d));
    const leftCanvas = document.getElementById('cadence-left-canvas');
    const rightCanvas = document.getElementById('cadence-right-canvas');
    if (!leftCanvas || !rightCanvas) return;
    if (!plan) {
      for (const c of [leftCanvas, rightCanvas]) {
        const ctx = c.getContext('2d');
        if (ctx) ctx.clearRect(0, 0, c.width, c.height);
      }
      const lh = document.getElementById('cad-left-hud');
      const rh = document.getElementById('cad-right-hud');
      const se = document.getElementById('cadence-summary');
      if (lh) lh.innerHTML = '';
      if (rh) rh.innerHTML = '';
      if (se) se.textContent = 'Cadence Compare requires at least two bounded numeric parameters to form a 2D plane.';
      return;
    }

    const prep = (canvas) => {
      const rect = canvas.getBoundingClientRect();
      if (rect.width < 10 || rect.height < 10) return null;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const w = Math.round(rect.width * dpr), h = Math.round(rect.height * dpr);
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      const ctx = canvas.getContext('2d');
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      return { ctx, cw: rect.width, ch: rect.height };
    };
    const L = prep(leftCanvas), R = prep(rightCanvas);
    if (!L || !R) return;

    const tilt = state.cadenceTilt;
    const t = Math.max(0, Math.min(1, state.cadenceT));

    const drawBackdrop = (ctx, cw, ch) => {
      const bg = ctx.createRadialGradient(cw * 0.5, ch * 0.5, 16, cw * 0.5, ch * 0.5, Math.max(cw, ch) * 0.72);
      bg.addColorStop(0, '#0d1a34');
      bg.addColorStop(0.65, '#070d1b');
      bg.addColorStop(1, '#03060e');
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, cw, ch);

      // Plane bounding box frame
      const corners = [[-1, -1], [1, -1], [1, 1], [-1, 1]].map((c) => cadenceProject(c[0], c[1], 0, cw, ch, tilt));
      if (corners.every(Boolean)) {
        ctx.fillStyle = 'rgba(10, 18, 36, 0.72)';
        ctx.strokeStyle = 'rgba(56, 189, 248, 0.32)';
        ctx.lineWidth = 1.2;
        ctx.beginPath();
        ctx.moveTo(corners[0][0], corners[0][1]);
        for (let k = 1; k < 4; k++) ctx.lineTo(corners[k][0], corners[k][1]);
        ctx.closePath();
        ctx.fill();
        ctx.stroke();
      }
    };

    const drawPoly = (ctx, pts, z, cw, ch, fill, stroke, lw) => {
      const proj = pts.map((p) => cadenceProject(p[0], p[1], z, cw, ch, tilt));
      if (proj.length < 3 || proj.some((p) => !p)) return null;
      ctx.beginPath();
      ctx.moveTo(proj[0][0], proj[0][1]);
      for (let k = 1; k < proj.length; k++) ctx.lineTo(proj[k][0], proj[k][1]);
      ctx.closePath();
      if (fill) { ctx.fillStyle = fill; ctx.fill(); }
      if (stroke) { ctx.strokeStyle = stroke; ctx.lineWidth = lw || 1; ctx.stroke(); }
      return proj;
    };

    // === LEFT PANE: Traditional Cadence (Page-Skip Stride / Fixed Grid) ===
    drawBackdrop(L.ctx, L.cw, L.ch);
    const doneProbes = Math.min(plan.probes.length, Math.max(1, Math.floor(t * plan.probes.length)));
    const hitSoFar = new Set();
    let redundantSoFar = 0;
    let inSubsetSoFar = 0;
    for (let i = 0; i < doneProbes; i++) {
      const pr = plan.probes[i];
      if (pr.cell >= 0) {
        hitSoFar.add(pr.cell);
        inSubsetSoFar++;
      }
      if (pr.redundant) redundantSoFar++;
    }

    // Draw true polygons faintly underneath; highlight missed cells in flashing crimson as race finishes
    const placedMissedLabels = [];
    for (let i = 0; i < plan.nCells; i++) {
      const c = plan.cells[i];
      const wasHit = hitSoFar.has(i);
      const isMissedEnd = t > 0.88 && plan.missedCells.has(i);
      const fill = isMissedEnd
        ? 'rgba(244, 63, 94, 0.44)'
        : (wasHit ? 'rgba(56, 189, 248, 0.12)' : 'rgba(30, 41, 59, 0.28)');
      const stroke = isMissedEnd ? '#fb7185' : 'rgba(71, 85, 105, 0.35)';
      drawPoly(L.ctx, c.pts, 0.005, L.cw, L.ch, fill, stroke, isMissedEnd ? 2.0 : 0.7);
      if (isMissedEnd) {
        const w = cadenceProject(c.witness[0], c.witness[1], 0.04, L.cw, L.ch, tilt);
        if (w && placedMissedLabels.every((p) => Math.hypot(p[0] - w[0], p[1] - w[1]) > 28)) {
          placedMissedLabels.push(w);
          L.ctx.font = '700 9.5px ui-monospace, SFMono-Regular, Menlo, monospace';
          L.ctx.fillStyle = '#fda4af';
          L.ctx.textAlign = 'center';
          L.ctx.fillText('MISSED', w[0], w[1]);
        }
      }
    }

    // Draw page-skip leap arcs (showing spans jumped blindly because endpoints matched!)
    if (plan.mode === 'skip') {
      for (const arc of plan.skipArcs) {
        if (arc.probeIdx >= doneProbes) continue;
        const p0 = cadenceProject(arc.a[0], arc.a[1], 0.02, L.cw, L.ch, tilt);
        const p1 = cadenceProject(arc.b[0], arc.b[1], 0.02, L.cw, L.ch, tilt);
        const pm = cadenceProject((arc.a[0] + arc.b[0]) * 0.5, (arc.a[1] + arc.b[1]) * 0.5, arc.jumped >= 0 ? 0.16 : 0.08, L.cw, L.ch, tilt);
        if (!p0 || !p1 || !pm) continue;
        L.ctx.save();
        L.ctx.setLineDash([4, 3]);
        L.ctx.strokeStyle = arc.jumped >= 0 ? 'rgba(244, 63, 94, 0.85)' : 'rgba(148, 163, 184, 0.30)';
        L.ctx.lineWidth = arc.jumped >= 0 ? 1.8 : 0.9;
        L.ctx.beginPath();
        L.ctx.moveTo(p0[0], p0[1]);
        L.ctx.quadraticCurveTo(pm[0], pm[1], p1[0], p1[1]);
        L.ctx.stroke();
        L.ctx.restore();
      }
    }

    // Draw executed probe dots (dim gray = redundant interior eval, bright cyan = first discovery)
    const dotR = plan.mode === 'dense' ? 1.6 : (plan.mode === 'grid' ? 2.6 : 3.4);
    for (let i = 0; i < doneProbes; i++) {
      const pr = plan.probes[i];
      const pt = cadenceProject(pr.x, pr.y, 0.015, L.cw, L.ch, tilt);
      if (!pt) continue;
      L.ctx.fillStyle = pr.redundant ? 'rgba(148, 163, 184, 0.48)' : '#22d3ee';
      L.ctx.beginPath();
      L.ctx.arc(pt[0], pt[1], pr.redundant ? dotR * 0.8 : dotR * 1.25, 0, Math.PI * 2);
      L.ctx.fill();
    }
    // Active scanning laser head on Left
    const lastP = plan.probes[doneProbes - 1];
    if (lastP && t < 0.99) {
      const lp = cadenceProject(lastP.x, lastP.y, 0.03, L.cw, L.ch, tilt);
      if (lp) {
        const g = L.ctx.createRadialGradient(lp[0], lp[1], 1, lp[0], lp[1], 14);
        g.addColorStop(0, 'rgba(255,255,255,0.95)');
        g.addColorStop(0.45, 'rgba(244,63,94,0.75)');
        g.addColorStop(1, 'rgba(244,63,94,0)');
        L.ctx.fillStyle = g;
        L.ctx.beginPath();
        L.ctx.arc(lp[0], lp[1], 14, 0, Math.PI * 2);
        L.ctx.fill();
      }
    }

    // === RIGHT PANE: Graphula Exact Cadence (Symbolic Hyperplanes -> Dual-Graph Wall Walk) ===
    drawBackdrop(R.ctx, R.cw, R.ch);
    const phase1 = Math.min(1, t / 0.28);
    const phase2 = Math.max(0, Math.min(1, (t - 0.28) / 0.14));
    const phase3 = Math.max(0, Math.min(1, (t - 0.42) / 0.54));

    const stepsDone = phase3 > 0 ? Math.min(plan.walkSteps.length, Math.max(1, Math.floor(phase3 * plan.walkSteps.length))) : 0;
    const walkedCells = new Set();
    const crossedWalls = new Set();
    for (let s = 0; s < stepsDone; s++) {
      walkedCells.add(plan.walkSteps[s].to);
      if (plan.walkSteps[s].wall) crossedWalls.add(plan.walkSteps[s].wall);
    }

    // Phase 2 & 3: Exact proven convex polytopes (extruded slightly in 3D when tilted!)
    if (phase2 > 0) {
      for (let i = 0; i < plan.nCells; i++) {
        const c = plan.cells[i];
        const isWalked = walkedCells.has(i);
        const isOpt = c.role === 'optimal' || c.role === 'plateau';
        const hLift = tilt ? ((isWalked ? (c.witness[2] || 0.25) * 0.42 : 0.04) * phase2) : 0;
        const rgba = hexToRgba(c.color, isWalked ? 0.62 : 0.16 * phase2);
        const fill = 'rgba(' + Math.round(rgba[0]*255) + ',' + Math.round(rgba[1]*255) + ',' + Math.round(rgba[2]*255) + ',' + rgba[3].toFixed(2) + ')';
        const stroke = isOpt && isWalked ? '#fbbf24' : (isWalked ? '#67e8f9' : 'rgba(56, 189, 248, 0.34)');
        // Extrude subtle side walls when tilted & walked
        if (tilt && hLift > 0.03) {
          for (let k = 0; k < c.pts.length; k++) {
            const a = c.pts[k], b = c.pts[(k + 1) % c.pts.length];
            const a0 = cadenceProject(a[0], a[1], 0, R.cw, R.ch, true);
            const b0 = cadenceProject(b[0], b[1], 0, R.cw, R.ch, true);
            const a1 = cadenceProject(a[0], a[1], hLift, R.cw, R.ch, true);
            const b1 = cadenceProject(b[0], b[1], hLift, R.cw, R.ch, true);
            if (a0 && b0 && a1 && b1) {
              R.ctx.fillStyle = 'rgba(' + Math.round(rgba[0]*170) + ',' + Math.round(rgba[1]*170) + ',' + Math.round(rgba[2]*200) + ',0.42)';
              R.ctx.beginPath();
              R.ctx.moveTo(a0[0], a0[1]); R.ctx.lineTo(b0[0], b0[1]); R.ctx.lineTo(b1[0], b1[1]); R.ctx.lineTo(a1[0], a1[1]);
              R.ctx.closePath(); R.ctx.fill();
            }
          }
        }
        drawPoly(R.ctx, c.pts, hLift, R.cw, R.ch, fill, stroke, isOpt && isWalked ? 2.1 : 1.0);
      }
    }

    // Phase 1: Exact rational walls shooting across the plane directly from the AST (0 point samples!)
    const wallsToShow = Math.max(1, Math.ceil(phase1 * plan.sharedWalls.length));
    for (let wi = 0; wi < Math.min(wallsToShow, plan.sharedWalls.length); wi++) {
      const w = plan.sharedWalls[wi];
      const frac = wi === wallsToShow - 1 ? Math.min(1, (phase1 * plan.sharedWalls.length) - wi) : 1;
      const bx = w.a[0] + (w.b[0] - w.a[0]) * frac;
      const by = w.a[1] + (w.b[1] - w.a[1]) * frac;
      const p0 = cadenceProject(w.a[0], w.a[1], 0.02, R.cw, R.ch, tilt);
      const p1 = cadenceProject(bx, by, 0.02, R.cw, R.ch, tilt);
      if (!p0 || !p1) continue;
      const isCrossed = crossedWalls.has(w);
      R.ctx.strokeStyle = isCrossed ? '#fbbf24' : 'rgba(34, 211, 238, 0.85)';
      R.ctx.lineWidth = isCrossed ? 2.4 : 1.5;
      R.ctx.beginPath();
      R.ctx.moveTo(p0[0], p0[1]);
      R.ctx.lineTo(p1[0], p1[1]);
      R.ctx.stroke();
    }

    // Phase 3: Dual-graph wall-crossing hops connecting exact witnesses across shared borders!
    R.ctx.save();
    for (let s = 1; s < stepsDone; s++) {
      const st = plan.walkSteps[s];
      const u = plan.cells[st.from], v = plan.cells[st.to];
      if (!u || !v) continue;
      const uz = tilt ? (u.witness[2] || 0.25) * 0.42 + 0.03 : 0.03;
      const vz = tilt ? (v.witness[2] || 0.25) * 0.42 + 0.03 : 0.03;
      const pu = cadenceProject(u.witness[0], u.witness[1], uz, R.cw, R.ch, tilt);
      const pv = cadenceProject(v.witness[0], v.witness[1], vz, R.cw, R.ch, tilt);
      if (!pu || !pv) continue;
      R.ctx.strokeStyle = s === stepsDone - 1 ? '#ffffff' : 'rgba(251, 191, 36, 0.72)';
      R.ctx.lineWidth = s === stepsDone - 1 ? 2.4 : 1.4;
      R.ctx.beginPath();
      R.ctx.moveTo(pu[0], pu[1]);
      if (st.wall) {
        const pm = cadenceProject(st.wall.mid[0], st.wall.mid[1], Math.max(uz, vz) + 0.06, R.cw, R.ch, tilt);
        if (pm) R.ctx.quadraticCurveTo(pm[0], pm[1], pv[0], pv[1]);
        else R.ctx.lineTo(pv[0], pv[1]);
      } else {
        R.ctx.lineTo(pv[0], pv[1]);
      }
      R.ctx.stroke();
    }
    R.ctx.restore();

    // Active dual-graph cursor orb + final max-margin gold target diamond
    if (stepsDone > 0) {
      const curCell = plan.cells[plan.walkSteps[stepsDone - 1].to];
      const cz = tilt ? (curCell.witness[2] || 0.25) * 0.42 + 0.05 : 0.04;
      const cp = cadenceProject(curCell.witness[0], curCell.witness[1], cz, R.cw, R.ch, tilt);
      if (cp) {
        const g = R.ctx.createRadialGradient(cp[0], cp[1], 1, cp[0], cp[1], 16);
        g.addColorStop(0, 'rgba(255,255,255,0.98)');
        g.addColorStop(0.45, 'rgba(34,211,238,0.85)');
        g.addColorStop(1, 'rgba(34,211,238,0)');
        R.ctx.fillStyle = g;
        R.ctx.beginPath();
        R.ctx.arc(cp[0], cp[1], 16, 0, Math.PI * 2);
        R.ctx.fill();
      }
    }
    if (phase3 >= 0.98 && plan.scene.beacons && plan.scene.beacons.length > 0) {
      const optB = plan.scene.beacons.find((b) => b.kind === 'optimum') || plan.scene.beacons[0];
      const bz = tilt ? (optB.pos[2] || 0.4) * 0.42 + 0.08 : 0.04;
      const bp = cadenceProject(optB.pos[0], optB.pos[1], bz, R.cw, R.ch, tilt);
      if (bp) {
        R.ctx.fillStyle = '#fbbf24';
        R.ctx.strokeStyle = '#ffffff';
        R.ctx.lineWidth = 1.6;
        R.ctx.beginPath();
        R.ctx.moveTo(bp[0], bp[1] - 7); R.ctx.lineTo(bp[0] + 6, bp[1]); R.ctx.lineTo(bp[0], bp[1] + 7); R.ctx.lineTo(bp[0] - 6, bp[1]);
        R.ctx.closePath(); R.ctx.fill(); R.ctx.stroke();
      }
    }

    // Update Live HUD cards & plain-English contrast bar
    const modeLabel = plan.mode === 'skip' ? 'PAGE-SKIP STRIDE' : (plan.mode === 'dense' ? 'DENSE 40×40 GRID' : 'GRID 16×16');
    const leftEvals = doneProbes * plan.recMult;
    const wastedPct = inSubsetSoFar > 0 ? Math.round((redundantSoFar / inSubsetSoFar) * 100) : 0;
    const finalWastedPct = plan.inSubsetProbes > 0 ? Math.round((plan.totalRedundant / plan.inSubsetProbes) * 100) : 0;
    const missedNow = plan.nCells - hitSoFar.size;
    const subsetTag = plan.cellsListed ? '' : ' [subset]';

    document.getElementById('cad-left-title').textContent = 'TRADITIONAL · ' + modeLabel;
    document.getElementById('cad-left-stat').textContent = leftEvals.toLocaleString() + ' full evals';
    document.getElementById('cad-left-hud').innerHTML =
      '<div class="chud-item"><span class="chud-k">Full DAG Evals</span><span class="chud-v bad">' + leftEvals.toLocaleString() + '</span></div>' +
      '<div class="chud-item"><span class="chud-k">Wasted Interior</span><span class="chud-v amber">' + wastedPct + '%' + subsetTag + '</span></div>' +
      '<div class="chud-item"><span class="chud-k">Cells Hit</span><span class="chud-v ' + (missedNow > 0 ? 'bad' : 'amber') + '">' + hitSoFar.size + ' / ' + plan.nCells + (missedNow > 0 ? ' (' + missedNow + ' missed)' : ' (unproven)') + '</span></div>';

    const phaseTxt = t < 0.28 ? '1. Extracting exact walls' : (t < 0.42 ? '2. Locking exact cells' : '3. Dual-graph wall walk');
    const crossingsDone = crossedWalls.size;
    let provenTxt;
    if (t < 0.28) {
      provenTxt = '0 / ' + plan.nCells + ' (extracting)';
    } else if (t < 0.42) {
      const locked = Math.min(plan.nCells, Math.max(1, Math.round(phase2 * plan.nCells)));
      provenTxt = locked + ' / ' + plan.nCells + ' (locking)';
    } else {
      const pct = Math.round((walkedCells.size / plan.nCells) * 100);
      provenTxt = walkedCells.size + ' / ' + plan.nCells + ' (' + pct + '%)';
    }
    document.getElementById('cad-right-stat').textContent = phaseTxt;
    document.getElementById('cad-right-hud').innerHTML =
      '<div class="chud-item"><span class="chud-k">Symbolic Pass</span><span class="chud-v good">1 pass (' + plan.recMult + (plan.recMult === 1 ? ' graph' : ' recs') + ')</span></div>' +
      '<div class="chud-item"><span class="chud-k">Border Hops</span><span class="chud-v">' + crossingsDone + ' hops (' + plan.sharedWalls.length + ' walls)</span></div>' +
      '<div class="chud-item"><span class="chud-k">Cells Proven</span><span class="chud-v good">' + provenTxt + '</span></div>';

    const sumEl = document.getElementById('cadence-summary');
    if (plan.mode === 'skip') {
      const jumpNote = plan.totalJumpedSpans > 0 ? ' plus ' + plan.totalJumpedSpans + ' matching-endpoint blind leaps' : '';
      sumEl.innerHTML =
        '<strong>Why Graphula is not page skipping:</strong> Coarse 8×8 stride + edge refinement ran <strong>' + plan.totalEvals.toLocaleString() + '</strong> full evals (' + finalWastedPct + '% redundant interior) and ' +
        (plan.missedCells.size > 0
          ? '<span class="warn-txt">missed ' + plan.missedCells.size + ' of ' + plan.nCells + ' exact regimes</span> (narrow cells falling between probes' + jumpNote + '). '
          : 'still had zero proof that no narrow cliff hides between probes. ') +
        'Graphula reads the AST once (<strong>1 pass, 0 grid samples</strong>) to extract all <strong>' + plan.sharedWalls.length + '</strong> exact i128 shared walls, then walks cell-to-cell across borders updating O(1) per crossing — proving <strong>' + plan.nCells + '/' + plan.nCells + '</strong> regimes.';
    } else {
      sumEl.innerHTML =
        '<strong>Fixed-cadence grid vs. Graphula:</strong> ' + esc(modeLabel) + ' executes <strong>' + plan.totalEvals.toLocaleString() + '</strong> full evaluations (' + finalWastedPct + '% redundant interior repeats' +
        (plan.missedCells.size > 0 ? ', <span class="warn-txt">missing ' + plan.missedCells.size + ' exact cell(s)</span>' : ', still with zero exact wall proof') +
        '). Graphula slices the plane in <strong>1 symbolic pass</strong> (' + plan.sharedWalls.length + ' exact borders) and proves all <strong>' + plan.nCells + '/' + plan.nCells + '</strong> polytopes with exact i128 margins.';
    }
  }

  // --- Right Floating Decision Inspector & Sensitivity Spectrum ---
  function drawSpectrum() {
    const canvas = document.getElementById('spectrum-canvas');
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    const w = canvas.width, h = canvas.height;
    ctx.clearRect(0, 0, w, h);

    const midY = h * 0.56;
    ctx.strokeStyle = 'rgba(148, 163, 184, 0.22)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(6, midY);
    ctx.lineTo(w - 6, midY);
    ctx.stroke();

    const items = [];
    if (state.rankRes && state.rankRes.ok) {
      for (const a of state.rankRes.axes || []) {
        const m = parseRat(a.nearest_label_flip_margin);
        const d = parseRat(a.nearest_label_flip_delta);
        items.push({
          label: a.axis,
          val: a.pruned_zero_influence ? 1.0 : (Number.isFinite(m) ? Math.min(1, m * 2.4) : 0.85),
          neg: Number.isFinite(d) && d < 0,
          pruned: !!a.pruned_zero_influence,
        });
      }
      for (const sa of state.rankRes.set_axes || []) {
        const dist = sa.min_flip_distance;
        items.push({
          label: sa.axis,
          val: sa.pruned_zero_influence ? 1.0 : (dist !== null && dist !== undefined ? Math.min(1, 0.25 * dist) : 0.9),
          neg: dist === 1,
          pruned: !!sa.pruned_zero_influence,
        });
      }
    }
    document.getElementById('insp-axes-count').textContent = items.length + (items.length === 1 ? ' axis' : ' axes');
    if (items.length === 0) return;

    const slotW = (w - 16) / Math.max(items.length, 6);
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      const cx = 10 + (i + 0.5) * slotW;
      const barW = Math.max(4, Math.min(14, slotW * 0.56));
      const upH = Math.max(4, it.val * (midY - 8));
      const dnH = Math.max(3, (1 - it.val) * (h - midY - 8));

      // Upward cyan safety headroom bar
      ctx.fillStyle = it.pruned ? 'rgba(100,116,139,0.55)' : 'rgba(34,211,238,0.88)';
      ctx.fillRect(cx - barW / 2, midY - upH, barW, upH);

      // Downward violet cliff urgency bar
      ctx.fillStyle = it.neg ? 'rgba(245,158,11,0.85)' : 'rgba(167,139,250,0.82)';
      ctx.fillRect(cx - barW / 2, midY + 1, barW, dnH);
    }
  }

  function renderInspector() {
    drawSpectrum();
    const statusEl = document.getElementById('insp-status');
    const primNameEl = document.getElementById('insp-primary-name');
    const verdictEl = document.getElementById('insp-verdict');
    const coordEl = document.getElementById('insp-coord');
    const barsEl = document.getElementById('insp-bars');
    const barsTitle = document.getElementById('insp-bars-title');
    const detailEl = document.getElementById('insp-detail');
    const syncBtn = document.getElementById('btn-sync-witness');

    const inPlaneWithCell = state.activeView === 'plane3d' && state.scene3d && state.selectedCellIdx >= 0;
    const cell = inPlaneWithCell ? state.scene3d.cells[state.selectedCellIdx] : null;
    syncBtn.classList.toggle('hidden', !cell);

    if (cell && state.scene3d.mode === 'tune2d' && cell.tuneCell) {
      const tc = cell.tuneCell;
      primNameEl.textContent = 'TUNING POLYGON ' + cell.id;
      verdictEl.textContent = 'F1 ' + formatPctExact(tc.f1);
      verdictEl.className = 'insp-verdict ' + (cell.role === 'optimal' ? 'amber' : (tc.feasible ? '' : 'rose'));
      statusEl.textContent = cell.role;
      statusEl.className = 'status-badge ' + (tc.feasible ? (cell.role === 'optimal' ? 'warn' : '') : 'danger');
      coordEl.innerHTML = esc(state.axisX) + '=' + esc(formatExactShort(tc.witness.x)) + '<br/>' + esc(state.axisY) + '=' + esc(formatExactShort(tc.witness.y));

      barsTitle.textContent = 'Exact Confusion Metrics';
      const rows = [
        { label: 'F1', pct: (parseRat(tc.f1) || 0) * 100, text: formatPctExact(tc.f1), cls: 'emerald' },
        { label: 'Precision', pct: (parseRat(tc.precision) || 0) * 100, text: formatPctExact(tc.precision), cls: '' },
        { label: 'Recall', pct: (parseRat(tc.recall) || 0) * 100, text: formatPctExact(tc.recall), cls: 'violet' },
        { label: 'FPR', pct: (parseRat(tc.fpr) || 0) * 100, text: formatPctExact(tc.fpr), cls: 'rose' },
        { label: 'Area share', pct: (parseRat(tc.area_fraction) || 0) * 100, text: cell.areaPct, cls: '' },
      ];
      barsEl.innerHTML = rows.map((r) =>
        '<div class="mbar-row"><span class="mbar-label">' + esc(r.label) + '</span>' +
        '<div class="mbar-track"><div class="mbar-fill ' + r.cls + '" style="width:' + Math.max(2, Math.min(100, r.pct)).toFixed(1) + '%"></div></div>' +
        '<span class="mbar-val">' + esc(r.text) + '</span></div>'
      ).join('');

      const regInfo = state.tune2dRes && state.tune2dRes.best_region
        ? '<br/>Best region margin: <code>' + esc(formatPctExact(state.tune2dRes.best_region.margin)) + '</code> at (' + esc(formatExactShort(state.tune2dRes.best_region.witness.x)) + ', ' + esc(formatExactShort(state.tune2dRes.best_region.witness.y)) + ')'
        : '';
      detailEl.innerHTML =
        'Counts: <code>TP=' + Number(tc.tp) + ' FP=' + Number(tc.fp) + ' TN=' + Number(tc.tn) + ' FN=' + Number(tc.fn) + '</code><br/>' +
        'Cost: <code>' + esc(formatExactShort(tc.weighted_cost)) + '</code> &middot; Exact area: <code>' + esc(formatExactShort(tc.area)) + '</code>' +
        regInfo;
      return;
    }

    if (cell && state.scene3d.mode === 'atlas2d') {
      primNameEl.textContent = '3D POLYTOPE ' + cell.id + ' (' + cell.areaPct + ')';
      const primOut = cell.outputs[state.primaryOutput] || Object.values(cell.outputs)[0];
      const fmt = primOut ? formatOutcome(primOut.at_witness) : { text: cell.id, status: 'determined' };
      verdictEl.textContent = fmt.text;
      verdictEl.className = 'insp-verdict ' + (cell.role === 'optimal' ? 'amber' : (fmt.status !== 'determined' ? 'rose' : ''));
      statusEl.textContent = cell.role;
      statusEl.className = 'status-badge ' + (cell.role === 'optimal' ? 'warn' : (cell.role === 'refusal' ? 'danger' : ''));
      coordEl.innerHTML = esc(state.axisX) + '=' + esc(formatExactShort(cell.witnessX)) + '<br/>' + esc(state.axisY) + '=' + esc(formatExactShort(cell.witnessY));

      barsTitle.textContent = 'Closed-Form Regime Outputs';
      const entries = Object.entries(cell.outputs || {});
      barsEl.innerHTML = entries.slice(0, 5).map(([k, v]) => {
        const f = formatOutcome(v.at_witness);
        const pct = Number.isFinite(f.num) ? Math.max(4, Math.min(100, Math.abs(f.num))) : (f.status === 'determined' ? 76 : 22);
        return '<div class="mbar-row"><span class="mbar-label">' + esc(k) + '</span>' +
          '<div class="mbar-track"><div class="mbar-fill ' + (k === state.zOutput ? '' : 'violet') + '" style="width:' + pct.toFixed(1) + '%"></div></div>' +
          '<span class="mbar-val">' + esc(f.text) + '</span></div>';
      }).join('');

      const fLines = Object.entries(cell.formulas || {}).slice(0, 4).map(([k, f]) => '<code>' + esc(k) + '</code> = ' + esc(f)).join('<br/>');
      const br = (cell.branches || []).slice(0, 6).join(', ') || 'none';
      detailEl.innerHTML = fLines + '<br/><span style="color:#8da2bd">Branches:</span> ' + esc(br);
      return;
    }

    // Point / Rule Flow inspection
    const primKey = state.primaryOutput || (allNodeIds(state.graph).slice(-1)[0] || '');
    primNameEl.textContent = 'OUTPUT · ' + primKey.toUpperCase();
    const outObj = state.evalRes && state.evalRes.ok && state.evalRes.outputs ? state.evalRes.outputs[primKey] : null;
    const fmt = formatOutcome(outObj);
    verdictEl.textContent = fmt.text;
    verdictEl.className = 'insp-verdict ' + (fmt.status !== 'determined' ? 'rose' : (fmt.text === 'block' || fmt.text === 'impersonation' ? 'amber' : ''));

    const stab = state.explainRes && state.explainRes.ok ? state.explainRes.stability : fmt.status;
    statusEl.textContent = stab;
    statusEl.className = 'status-badge ' + (stab === 'borderline' || stab === 'cliff_edge' ? 'warn' : (fmt.status !== 'determined' ? 'danger' : ''));

    if (state.scrubberMode === 'records' && state.records[state.recordIdx]) {
      const rec = state.records[state.recordIdx];
      const exp = rec.expected && rec.expected[primKey] ? 'exp: ' + rec.expected[primKey] : '';
      coordEl.innerHTML = esc(rec.id || ('row-' + (state.recordIdx + 1))) + (exp ? '<br/>' + esc(exp) : '');
    } else if (state.sweepAxis) {
      coordEl.innerHTML = esc(state.sweepAxis) + '<br/>= ' + esc(String(state.params[state.sweepAxis]));
    } else {
      coordEl.textContent = '';
    }

    barsTitle.textContent = 'Live Outputs & Flip Proximity';
    const barRows = [];
    if (state.evalRes && state.evalRes.outputs) {
      for (const [k, v] of Object.entries(state.evalRes.outputs)) {
        const fo = formatOutcome(v);
        const pct = Number.isFinite(fo.num) ? Math.max(4, Math.min(100, Math.abs(fo.num) > 100 ? Math.min(100, Math.log10(Math.abs(fo.num) + 1) * 18) : Math.abs(fo.num))) : (fo.status === 'determined' ? 78 : 20);
        barRows.push({ label: k, pct, text: fo.text, cls: k === primKey ? '' : 'violet' });
      }
    }
    barsEl.innerHTML = barRows.slice(0, 6).map((r) =>
      '<div class="mbar-row"><span class="mbar-label">' + esc(r.label) + '</span>' +
      '<div class="mbar-track"><div class="mbar-fill ' + r.cls + '" style="width:' + r.pct.toFixed(1) + '%"></div></div>' +
      '<span class="mbar-val">' + esc(r.text) + '</span></div>'
    ).join('');

    const branches = (state.evalRes && state.evalRes.active_branches) || [];
    const tip = state.explainRes && state.explainRes.closest_tipping_point
      ? '<br/><span style="color:#f59e0b">Tipping point:</span> ' + esc(state.explainRes.closest_tipping_point)
      : '';
    const recSummary = state.explainRes && state.explainRes.recommendation
      ? '<br/><span style="color:#22d3ee">Minimal flip:</span> ' + esc(state.explainRes.recommendation.summary)
      : '';
    detailEl.innerHTML =
      '<span style="color:#8da2bd">Active branches (' + branches.length + '):</span> ' +
      esc(branches.length ? branches.join(', ') : 'none') + tip + recSummary;
  }

  function renderHeroStats() {
    if (!state.graph) return;
    document.getElementById('graph-title').textContent = state.graph.title || state.graph.id;
    document.getElementById('hero-chip').textContent = state.graph.id;
    const np = (state.graph.params || []).length;
    const nc = (state.graph.circumstances || []).length;
    const nn = (state.graph.nodes || []).length;
    let extra = '';
    if (state.scene3d) {
      extra = ' · ' + state.scene3d.cells.length + (state.scene3d.mode === 'tune2d' ? ' exact tuning polygons' : ' exact 2D polytopes');
    } else if (state.atlas1dRes && state.atlas1dRes.ok) {
      extra = ' · ' + (state.atlas1dRes.regimes || []).length + ' exact 1D regimes';
    }
    document.getElementById('hero-stats').textContent =
      np + ' params · ' + nc + ' circumstances · ' + nn + ' DAG nodes' + extra + ' · 0 floats';
  }

  // --- Bottom Scrubber Dock ---
  function renderScrubberUI() {
    const tokensEl = document.getElementById('scrubber-tokens');
    const ticksEl = document.getElementById('cliff-ticks');
    const slider = document.getElementById('scrubber-slider');
    const counter = document.getElementById('scrubber-counter');
    const readout = document.getElementById('scrubber-readout');
    const hasRecs = state.records.length > 0;
    document.getElementById('scrub-mode-records').disabled = !hasRecs;
    document.getElementById('scrub-mode-axis').classList.toggle('active', state.scrubberMode === 'axis');
    document.getElementById('scrub-mode-records').classList.toggle('active', state.scrubberMode === 'records');

    if (state.scrubberMode === 'records' && hasRecs) {
      ticksEl.innerHTML = '';
      slider.min = '0';
      slider.max = String(state.records.length - 1);
      slider.step = '1';
      slider.value = String(state.recordIdx);
      counter.textContent = (state.recordIdx + 1) + ' / ' + state.records.length + ' records';
      const curRec = state.records[state.recordIdx];
      readout.textContent = (curRec && curRec.id) ? curRec.id : ('row-' + (state.recordIdx + 1));

      tokensEl.innerHTML = state.records.map((r, idx) => {
        const cls = 'tok-pill' + (idx === state.recordIdx ? ' active' : '');
        return '<button type="button" class="' + cls + '" data-ridx="' + idx + '">' + esc(r.id || ('row-' + (idx + 1))) + '</button>';
      }).join('');
      tokensEl.querySelectorAll('.tok-pill').forEach((btn) => {
        btn.addEventListener('click', () => {
          state.recordIdx = Number(btn.dataset.ridx);
          applyRecordToState(state.records[state.recordIdx]);
          renderParamControls();
          recomputePoint();
        });
      });
      return;
    }

    // Sweep Axis mode with exact cliff boundary diamonds!
    const pdef = (state.graph.params || []).find((p) => p.name === state.sweepAxis);
    if (!pdef || pdef.min === undefined || pdef.max === undefined) {
      tokensEl.innerHTML = '<span style="color:#64748b;font-size:11px">No bounded numeric sweep axis</span>';
      ticksEl.innerHTML = '';
      counter.textContent = '—';
      readout.textContent = '—';
      return;
    }
    const lo = parseRat(pdef.min), hi = parseRat(pdef.max);
    const cur = parseRat(state.params[state.sweepAxis]);
    const step = (hi - lo) > 2000 ? Math.max(1, Math.round((hi - lo) / 400)) : 1;
    slider.min = String(lo);
    slider.max = String(hi);
    slider.step = String(step);
    slider.value = String(Number.isFinite(cur) ? cur : lo);
    readout.textContent = state.sweepAxis + ' = ' + String(state.params[state.sweepAxis]);

    const bounds = (state.atlas1dRes && state.atlas1dRes.ok && state.atlas1dRes.boundaries) || [];
    const regimes = (state.atlas1dRes && state.atlas1dRes.ok && state.atlas1dRes.regimes) || [];
    counter.textContent = regimes.length + ' regimes · ' + bounds.length + ' cliffs';

    ticksEl.innerHTML = bounds.map((b) => {
      const bv = parseRat(b.at);
      const pct = hi > lo ? ((bv - lo) / (hi - lo)) * 100 : 0;
      return '<i class="cliff-tick" style="left:' + Math.max(0, Math.min(100, pct)).toFixed(2) + '%" title="Cliff at ' + esc(b.at) + ' (' + esc(b.kind) + ')"></i>';
    }).join('');

    // Clickable cliff checkpoint pills
    const pills = [
      { label: 'min ' + pdef.min, val: String(pdef.min) },
      ...bounds.slice(0, 12).map((b) => ({ label: 'cliff ' + formatExactShort(b.at), val: String(b.at) })),
      { label: 'max ' + pdef.max, val: String(pdef.max) },
    ];
    tokensEl.innerHTML = pills.map((p) => {
      const active = String(state.params[state.sweepAxis]) === p.val;
      return '<button type="button" class="tok-pill' + (active ? ' active' : '') + '" data-aval="' + esc(p.val) + '">' + esc(p.label) + '</button>';
    }).join('');
    tokensEl.querySelectorAll('.tok-pill').forEach((btn) => {
      btn.addEventListener('click', () => {
        state.params[state.sweepAxis] = btn.dataset.aval;
        renderParamControls();
        recomputePoint();
      });
    });
  }

  // --- Parameters & Circumstances Interactive Controls ---
  function renderParamControls() {
    const slidersEl = document.getElementById('param-sliders');
    const circsEl = document.getElementById('circ-controls');
    if (!state.graph) return;

    slidersEl.innerHTML = (state.graph.params || []).map((p) => {
      const lo = p.min !== undefined ? parseRat(p.min) : 0;
      const hi = p.max !== undefined ? parseRat(p.max) : 100;
      const curRaw = state.params[p.name];
      const curNum = curRaw === null ? lo : parseRat(curRaw);
      const step = (hi - lo) > 2000 ? Math.max(1, Math.round((hi - lo) / 400)) : 1;
      return '<div class="slider-row">' +
        '<div class="slider-head"><span>' + esc(p.name) + (p.unit ? ' (' + esc(p.unit) + ')' : '') + '</span>' +
        '<span class="val" data-pval="' + esc(p.name) + '">' + esc(curRaw === null ? 'missing' : String(curRaw)) + '</span></div>' +
        '<input type="range" data-pname="' + esc(p.name) + '" min="' + lo + '" max="' + hi + '" step="' + step + '" value="' + (Number.isFinite(curNum) ? curNum : lo) + '"/>' +
        '</div>';
    }).join('');

    slidersEl.querySelectorAll('input[type="range"]').forEach((inp) => {
      inp.addEventListener('input', () => {
        const name = inp.dataset.pname;
        state.params[name] = String(inp.value);
        const span = slidersEl.querySelector('[data-pval="' + CSS.escape(name) + '"]');
        if (span) span.textContent = String(inp.value);
        recomputePoint();
      });
      inp.addEventListener('change', () => {
        if (state.activeView === 'plane3d' || state.planeMode === 'atlas2d') recomputePlane3D();
      });
    });

    circsEl.innerHTML = (state.graph.circumstances || []).map((c) => {
      const isSet = c.kind === 'set';
      const cur = state.circumstances[c.name];
      const chips = (c.values || []).map((v) => {
        const on = isSet ? (Array.isArray(cur) && cur.includes(v)) : cur === v;
        const cls = 'chip-btn' + (on ? (isSet ? ' set-active' : ' active') : '');
        return '<button type="button" class="' + cls + '" data-cname="' + esc(c.name) + '" data-cval="' + esc(v) + '" data-cset="' + (isSet ? '1' : '0') + '">' + esc(v) + '</button>';
      }).join('');
      return '<div class="slider-row">' +
        '<div class="slider-head"><span>' + esc(c.name) + (isSet ? ' [set]' : '') + '</span>' +
        '<span class="val">' + esc(isSet ? '{' + (Array.isArray(cur) ? cur.join(', ') : '') + '}' : String(cur)) + '</span></div>' +
        '<div class="chip-row">' + chips + '</div></div>';
    }).join('');

    circsEl.querySelectorAll('.chip-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        const cname = btn.dataset.cname;
        const cval = btn.dataset.cval;
        if (btn.dataset.cset === '1') {
          const cur = Array.isArray(state.circumstances[cname]) ? state.circumstances[cname].slice() : [];
          const idx = cur.indexOf(cval);
          if (idx >= 0) cur.splice(idx, 1); else cur.push(cval);
          cur.sort();
          state.circumstances[cname] = cur;
        } else {
          state.circumstances[cname] = cval;
        }
        renderParamControls();
        recomputePoint();
        recomputePlane3D();
      });
    });
  }

  function populateAxisSelectors() {
    const bp = boundedParams(state.graph);
    const numNodes = numericNodeIds(state.graph);
    const fillSelect = (id, opts, selected) => {
      const sel = document.getElementById(id);
      sel.innerHTML = opts.map((o) => '<option value="' + esc(o) + '"' + (o === selected ? ' selected' : '') + '>' + esc(o) + '</option>').join('');
    };
    const pNames = bp.map((p) => p.name);
    if (!pNames.includes(state.axisX)) state.axisX = pNames[0] || '';
    if (!pNames.includes(state.axisY) || state.axisY === state.axisX) state.axisY = pNames.find((n) => n !== state.axisX) || pNames[0] || '';
    if (!pNames.includes(state.sweepAxis)) state.sweepAxis = state.axisX;
    if (state.zOutput && !numNodes.includes(state.zOutput)) state.zOutput = '';
    if (state.optObjective && !numNodes.includes(state.optObjective)) state.optObjective = numNodes[0] || '';
    if (!state.optObjective && numNodes.length > 0) state.optObjective = state.zOutput || numNodes[0];

    fillSelect('sel-axis-x', pNames, state.axisX);
    fillSelect('sel-axis-y', pNames, state.axisY);
    fillSelect('sel-z-out', ['(auto tier)', ...numNodes], state.zOutput || '(auto tier)');
    fillSelect('sel-opt-obj', numNodes.length > 0 ? numNodes : ['(none)'], state.optObjective || '(none)');
    document.getElementById('sel-opt-dir').value = state.optDirection;
    document.getElementById('inp-flip-target').value = state.flipTarget || '';
  }

  function loadGraphIntoStudio(graph, presetMeta) {
    state.graph = graph;
    state.topology = analyzeGraphTopology(graph);
    state.pinnedFlowNode = null;
    state.hoveredFlowNode = null;

    const defs = defaultStateForGraph(graph);
    state.params = defs.params;
    state.circumstances = defs.circumstances;

    if (presetMeta) {
      state.preset = presetMeta;
      state.axisX = presetMeta.axisX;
      state.axisY = presetMeta.axisY;
      state.zOutput = presetMeta.zOutput;
      state.primaryOutput = presetMeta.primaryOutput;
      state.sweepAxis = presetMeta.sweepAxis || presetMeta.axisX;
      state.optObjective = presetMeta.optObjective || presetMeta.zOutput || '';
      state.optDirection = presetMeta.optDirection || 'maximize';
      state.flipTarget = presetMeta.flipTarget || '';
      state.flipStart = presetMeta.flipStart || null;
      state.records = parseJsonlRecords(presetMeta.jsonl);
      state.recordIdx = 0;
      state.planeMode = presetMeta.defaultMode === 'tune2d' && state.records.length > 0 ? 'tune2d' : 'atlas2d';
      state.scrubberMode = state.records.length > 0 ? 'records' : 'axis';
      if (state.scrubberMode === 'records' && state.records.length > 0) {
        applyRecordToState(state.records[0]);
      }
    } else {
      const bp = boundedParams(graph);
      const nodes = allNodeIds(graph);
      const numNodes = numericNodeIds(graph);
      state.preset = null;
      state.axisX = bp[0] ? bp[0].name : '';
      state.axisY = bp[1] ? bp[1].name : '';
      state.sweepAxis = state.axisX;
      state.primaryOutput = nodes[nodes.length - 1] || '';
      state.zOutput = numNodes[0] || '';
      state.optObjective = numNodes[0] || '';
      state.flipTarget = '';
      state.flipStart = null;
      state.planeMode = 'atlas2d';
      state.records = [];
      state.scrubberMode = 'axis';
    }

    document.getElementById('ir-editor').value = JSON.stringify(graph, null, 2);
    document.getElementById('ir-valid-pill').textContent = 'Valid graphula/v1';
    document.getElementById('ir-valid-pill').classList.remove('invalid');
    document.getElementById('ir-error-msg').textContent = '';

    updatePlaneModeButtons();
    populateAxisSelectors();
    renderParamControls();
    recomputePoint();
    recomputePlane3D();
  }

  function updatePlaneModeButtons() {
    const hasTune = !!(state.preset && state.preset.jsonl);
    const tuneBtn = document.getElementById('mode-tune2d');
    tuneBtn.disabled = !hasTune;
    if (!hasTune && state.planeMode === 'tune2d') state.planeMode = 'atlas2d';
    document.getElementById('mode-atlas2d').classList.toggle('active', state.planeMode === 'atlas2d');
    tuneBtn.classList.toggle('active', state.planeMode === 'tune2d');
    document.getElementById('wrap-sel-z').classList.toggle('hidden', state.planeMode === 'tune2d');
    document.getElementById('wrap-sel-obj').classList.toggle('hidden', state.planeMode !== 'tune2d');
  }

  // --- Event Wiring ---
  function wireEvents() {
    // View tabs
    document.querySelectorAll('.tab-btn').forEach((btn) => {
      btn.addEventListener('click', () => switchView(btn.dataset.view));
    });
    document.getElementById('btn-flow-cadence').addEventListener('click', () => switchView('cadence'));
    document.getElementById('btn-flow-jump3d').addEventListener('click', () => switchView('plane3d'));

    // Cadence Compare controls
    const setCadMode = (mode, activeId) => {
      state.cadenceMode = mode;
      state.cadenceT = 0;
      state.cadencePlan = buildCadencePlan(state.scene3d);
      ['cad-mode-skip', 'cad-mode-grid', 'cad-mode-dense'].forEach((id) => document.getElementById(id).classList.toggle('active', id === activeId));
      drawCadenceCompare();
    };
    document.getElementById('cad-mode-skip').addEventListener('click', () => setCadMode('skip', 'cad-mode-skip'));
    document.getElementById('cad-mode-grid').addEventListener('click', () => setCadMode('grid', 'cad-mode-grid'));
    document.getElementById('cad-mode-dense').addEventListener('click', () => setCadMode('dense', 'cad-mode-dense'));
    document.getElementById('cad-tilt').addEventListener('click', (e) => {
      state.cadenceTilt = !state.cadenceTilt;
      e.currentTarget.classList.toggle('active', state.cadenceTilt);
      drawCadenceCompare();
    });
    document.getElementById('cad-play').addEventListener('click', (e) => {
      state.cadencePlaying = !state.cadencePlaying;
      e.currentTarget.textContent = state.cadencePlaying ? 'Pause' : 'Play';
      e.currentTarget.classList.toggle('active', state.cadencePlaying);
    });
    document.getElementById('cad-replay').addEventListener('click', () => {
      state.cadenceT = 0;
      state.cadencePlaying = true;
      const pb = document.getElementById('cad-play');
      pb.textContent = 'Pause';
      pb.classList.add('active');
      drawCadenceCompare();
    });

    // Preset selector
    const presetSel = document.getElementById('preset-select');
    const presets = window.GRAPHULA_PRESETS || [];
    presetSel.innerHTML = presets.map((p) => '<option value="' + esc(p.key) + '">' + esc(p.label) + '</option>').join('');
    presetSel.addEventListener('change', () => {
      const p = presets.find((x) => x.key === presetSel.value);
      if (p) loadGraphIntoStudio(p.graph, p);
    });

    // Plane 3D mode & selectors
    document.getElementById('mode-atlas2d').addEventListener('click', () => {
      state.planeMode = 'atlas2d';
      updatePlaneModeButtons();
      recomputePlane3D();
    });
    document.getElementById('mode-tune2d').addEventListener('click', () => {
      if (!state.preset || !state.preset.jsonl) return;
      state.planeMode = 'tune2d';
      updatePlaneModeButtons();
      recomputePlane3D();
    });
    document.getElementById('sel-axis-x').addEventListener('change', (e) => {
      const nextX = e.target.value;
      if (nextX === state.axisY) state.axisY = state.axisX;
      state.axisX = nextX;
      state.flipStart = null;
      populateAxisSelectors();
      recomputePlane3D();
    });
    document.getElementById('sel-axis-y').addEventListener('change', (e) => {
      const nextY = e.target.value;
      if (nextY === state.axisX) state.axisX = state.axisY;
      state.axisY = nextY;
      state.flipStart = null;
      populateAxisSelectors();
      recomputePlane3D();
    });
    document.getElementById('sel-z-out').addEventListener('change', (e) => {
      state.zOutput = e.target.value === '(auto tier)' ? '' : e.target.value;
      recomputePlane3D();
    });
    document.getElementById('sel-tune-obj').addEventListener('change', (e) => { state.tuneObjective = e.target.value; recomputePlane3D(); });

    // Camera presets
    const setCam = (yaw, pitch, dist, activeId) => {
      state.cam = { yaw, pitch, dist, panX: 0, panY: 0.04 };
      ['cam-orbit', 'cam-top', 'cam-side'].forEach((id) => document.getElementById(id).classList.toggle('active', id === activeId));
      redrawWebGL();
    };
    document.getElementById('cam-orbit').addEventListener('click', () => setCam(-0.72, 0.46, 4.15, 'cam-orbit'));
    document.getElementById('cam-top').addEventListener('click', () => setCam(0.0, 1.50, 3.65, 'cam-top'));
    document.getElementById('cam-side').addEventListener('click', () => setCam(-0.12, 0.16, 3.95, 'cam-side'));
    document.getElementById('cam-spin').addEventListener('click', (e) => {
      state.camSpin = !state.camSpin;
      e.currentTarget.classList.toggle('active', state.camSpin);
    });
    document.getElementById('rng-z-scale').addEventListener('input', (e) => {
      state.zScale = Math.max(0.5, Math.min(3.0, Number(e.target.value) || 1.65));
      redrawWebGL();
    });
    document.getElementById('cam-wire').addEventListener('click', (e) => {
      state.showWire = !state.showWire;
      e.currentTarget.classList.toggle('active', state.showWire);
      redrawWebGL();
    });
    document.getElementById('cam-opt').addEventListener('click', (e) => {
      state.showOptBeacon = !state.showOptBeacon;
      e.currentTarget.classList.toggle('active', state.showOptBeacon);
      recomputePlane3D();
    });
    document.getElementById('cam-flip').addEventListener('click', (e) => {
      state.showFlipArc = !state.showFlipArc;
      e.currentTarget.classList.toggle('active', state.showFlipArc);
      recomputePlane3D();
    });

    // Flow canvas 3D orbit / pan / zoom + hover & click pin
    const flowCanvas = document.getElementById('flow-canvas');
    let flowDrag = null;
    const findHit = (e) => {
      const rect = flowCanvas.getBoundingClientRect();
      const mx = e.clientX - rect.left, my = e.clientY - rect.top;
      let best = null, bestD = 26;
      for (const n of flowHitBoxes) {
        const d = Math.hypot(n.x - mx, n.y - my);
        if (d < bestD) { bestD = d; best = n; }
      }
      return best;
    };
    flowCanvas.addEventListener('pointerdown', (e) => {
      flowCanvas.setPointerCapture(e.pointerId);
      flowDrag = { x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, pan: e.shiftKey || e.button === 2 };
    });
    flowCanvas.addEventListener('contextmenu', (e) => e.preventDefault());
    flowCanvas.addEventListener('pointermove', (e) => {
      if (flowDrag) {
        const dx = e.clientX - flowDrag.x, dy = e.clientY - flowDrag.y;
        flowDrag.x = e.clientX; flowDrag.y = e.clientY;
        if (flowDrag.pan) {
          state.flowCam.panX -= dx * 0.005;
          state.flowCam.panY += dy * 0.005;
        } else {
          state.flowCam.yaw -= dx * 0.007;
          state.flowCam.pitch = Math.max(-0.85, Math.min(0.95, state.flowCam.pitch + dy * 0.007));
        }
        drawRuleFlow(performance.now());
      } else {
        const hit = findHit(e);
        if ((hit && hit.key) !== (state.hoveredFlowNode && state.hoveredFlowNode.key)) {
          state.hoveredFlowNode = hit;
          flowCanvas.style.cursor = hit ? 'pointer' : 'grab';
          drawRuleFlow(performance.now());
        }
      }
    });
    flowCanvas.addEventListener('pointerup', (e) => {
      if (flowDrag && Math.hypot(e.clientX - flowDrag.sx, e.clientY - flowDrag.sy) < 5) {
        const hit = findHit(e);
        state.pinnedFlowNode = (hit && state.pinnedFlowNode && hit.key === state.pinnedFlowNode.key) ? null : hit;
        drawRuleFlow(performance.now());
      }
      flowDrag = null;
    });
    flowCanvas.addEventListener('pointercancel', () => { flowDrag = null; });
    flowCanvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.flowCam.dist = Math.max(2.4, Math.min(9.5, state.flowCam.dist * (1 + e.deltaY * 0.0012)));
      drawRuleFlow(performance.now());
    }, { passive: false });
    const setFlowView = (yaw, pitch, dist, activeId) => {
      state.flowCam.yaw = yaw; state.flowCam.pitch = pitch; state.flowCam.dist = dist;
      state.flowCam.panX = 0; state.flowCam.panY = -0.02;
      ['btn-flow-3d', 'btn-flow-front'].forEach((id) => document.getElementById(id).classList.toggle('active', id === activeId));
      drawRuleFlow(performance.now());
    };
    document.getElementById('btn-flow-3d').addEventListener('click', () => setFlowView(-0.34, 0.16, 5.45, 'btn-flow-3d'));
    document.getElementById('btn-flow-front').addEventListener('click', () => setFlowView(0.0, 0.03, 5.15, 'btn-flow-front'));
    document.getElementById('btn-flow-spin').addEventListener('click', (e) => {
      state.flowCam.spin = !state.flowCam.spin;
      e.currentTarget.classList.toggle('active', state.flowCam.spin);
    });
    document.getElementById('btn-flow-pulse').addEventListener('click', (e) => {
      state.flowPulse = !state.flowPulse;
      e.currentTarget.classList.toggle('active', state.flowPulse);
    });

    // WebGL pointer orbit / pan / click picking
    const glCanvas = document.getElementById('gl-canvas');
    let drag = null;
    glCanvas.addEventListener('pointerdown', (e) => {
      glCanvas.setPointerCapture(e.pointerId);
      drag = { x: e.clientX, y: e.clientY, sx: e.clientX, sy: e.clientY, pan: e.shiftKey || e.button === 2 };
    });
    glCanvas.addEventListener('contextmenu', (e) => e.preventDefault());
    glCanvas.addEventListener('pointermove', (e) => {
      if (drag) {
        const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        drag.x = e.clientX; drag.y = e.clientY;
        if (drag.pan) {
          state.cam.panX -= dx * 0.004;
          state.cam.panY += dy * 0.004;
        } else {
          state.cam.yaw -= dx * 0.008;
          state.cam.pitch = Math.max(0.08, Math.min(1.52, state.cam.pitch + dy * 0.008));
        }
        redrawWebGL();
      } else {
        const hit = pickCell3D(e.clientX, e.clientY);
        if (hit !== state.hoveredCellIdx) {
          state.hoveredCellIdx = hit;
          glCanvas.style.cursor = hit >= 0 ? 'pointer' : 'grab';
          redrawWebGL();
        }
      }
    });
    glCanvas.addEventListener('pointerup', (e) => {
      if (drag && Math.hypot(e.clientX - drag.sx, e.clientY - drag.sy) < 5) {
        const hit = pickCell3D(e.clientX, e.clientY);
        if (hit >= 0) {
          state.selectedCellIdx = hit;
          renderInspector();
          redrawWebGL();
        }
      }
      drag = null;
    });
    glCanvas.addEventListener('pointercancel', () => { drag = null; });
    glCanvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      state.cam.dist = Math.max(1.4, Math.min(9.0, state.cam.dist * (1 + e.deltaY * 0.0012)));
      redrawWebGL();
    }, { passive: false });

    // Sync selected 3D witness back to Rule Flow!
    document.getElementById('btn-sync-witness').addEventListener('click', () => {
      if (!state.scene3d || state.selectedCellIdx < 0) return;
      const cell = state.scene3d.cells[state.selectedCellIdx];
      state.params[state.axisX] = cell.witnessX;
      state.params[state.axisY] = cell.witnessY;
      state.scrubberMode = 'axis';
      renderParamControls();
      recomputePoint();
      switchView('flow');
    });

    // Parameters & IR Editor controls
    document.getElementById('btn-apply-overlays').addEventListener('click', () => {
      state.flipTarget = document.getElementById('inp-flip-target').value.trim();
      const selObj = document.getElementById('sel-opt-obj').value;
      state.optObjective = selObj === '(none)' ? '' : selObj;
      state.optDirection = document.getElementById('sel-opt-dir').value;
      recomputePoint();
      recomputePlane3D();
      switchView('plane3d');
    });
    document.getElementById('btn-apply-ir').addEventListener('click', () => {
      const raw = document.getElementById('ir-editor').value;
      const pill = document.getElementById('ir-valid-pill');
      const errEl = document.getElementById('ir-error-msg');
      let parsed;
      try {
        parsed = JSON.parse(raw);
      } catch (e) {
        pill.textContent = 'Invalid JSON';
        pill.classList.add('invalid');
        errEl.textContent = e.message;
        return;
      }
      const v = callWasm('graphula_wasm_validate', raw);
      if (!v || !v.ok) {
        pill.textContent = 'Invalid graphula/v1';
        pill.classList.add('invalid');
        errEl.textContent = (v && v.error) || 'Validation failed';
        return;
      }
      loadGraphIntoStudio(parsed, null);
    });

    // Bottom Scrubber
    document.getElementById('scrub-mode-axis').addEventListener('click', () => {
      state.scrubberMode = 'axis';
      recomputePoint();
    });
    document.getElementById('scrub-mode-records').addEventListener('click', () => {
      if (state.records.length === 0) return;
      state.scrubberMode = 'records';
      applyRecordToState(state.records[state.recordIdx]);
      renderParamControls();
      recomputePoint();
    });
    document.getElementById('scrubber-slider').addEventListener('input', (e) => {
      if (state.scrubberMode === 'records' && state.records.length > 0) {
        state.recordIdx = Math.max(0, Math.min(state.records.length - 1, Number(e.target.value)));
        applyRecordToState(state.records[state.recordIdx]);
      } else if (state.sweepAxis) {
        state.params[state.sweepAxis] = String(e.target.value);
      }
      renderParamControls();
      recomputePoint();
    });
    const stepScrub = (dir) => {
      if (state.scrubberMode === 'records' && state.records.length > 0) {
        state.recordIdx = (state.recordIdx + dir + state.records.length) % state.records.length;
        applyRecordToState(state.records[state.recordIdx]);
        renderParamControls();
        recomputePoint();
        return;
      }
      const pdef = (state.graph.params || []).find((p) => p.name === state.sweepAxis);
      if (!pdef || pdef.min === undefined || pdef.max === undefined) return;
      const bounds = (state.atlas1dRes && state.atlas1dRes.boundaries) || [];
      const stops = [String(pdef.min), ...bounds.map((b) => String(b.at)), String(pdef.max)];
      const cur = parseRat(state.params[state.sweepAxis]);
      let nextVal = stops[0];
      if (dir > 0) {
        nextVal = stops.find((s) => parseRat(s) > cur + 1e-9) || stops[0];
      } else {
        const prevs = stops.filter((s) => parseRat(s) < cur - 1e-9);
        nextVal = prevs.length ? prevs[prevs.length - 1] : stops[stops.length - 1];
      }
      state.params[state.sweepAxis] = nextVal;
      renderParamControls();
      recomputePoint();
    };
    document.getElementById('btn-prev').addEventListener('click', () => stepScrub(-1));
    document.getElementById('btn-next').addEventListener('click', () => stepScrub(1));
    document.getElementById('btn-play').addEventListener('click', (e) => {
      state.playing = !state.playing;
      e.currentTarget.innerHTML = state.playing ? '&#10074;&#10074;' : '&#9654;';
      if (state.playing) {
        state.playTimer = setInterval(() => stepScrub(1), 1150);
      } else if (state.playTimer) {
        clearInterval(state.playTimer);
        state.playTimer = null;
      }
    });

    // 1-click Export standalone zero-CDN 3D HTML from WASM
    document.getElementById('btn-export-3d').addEventListener('click', () => {
      if (!wasmExports || !state.graph) return;
      let req;
      let filename;
      if (state.planeMode === 'tune2d' && state.preset && state.preset.jsonl) {
        req = {
          mode: 'tune2d_3d',
          graph: state.graph,
          axis_x: state.axisX,
          axis_y: state.axisY,
          output: state.primaryOutput || 'verdict',
          positive: state.preset.positive || 'impersonation',
          objective: state.tuneObjective,
          jsonl: state.preset.jsonl,
        };
        filename = (state.graph.id || 'graphula') + '-tune2d-3d.html';
      } else {
        req = {
          mode: 'atlas2d_3d',
          graph: state.graph,
          axis_x: state.axisX,
          axis_y: state.axisY,
          circumstances: state.circumstances,
          params: state.params,
          outputs: allNodeIds(state.graph),
        };
        const numNodes = numericNodeIds(state.graph);
        if (state.zOutput && numNodes.includes(state.zOutput)) req.z_output = state.zOutput;
        if (state.showOptBeacon && state.optObjective && state.opt2dRes && state.opt2dRes.ok) {
          req.objective = state.optObjective;
          req.direction = state.optDirection;
        }
        if (state.showFlipArc && state.flipTarget && state.flip2dRes && state.flip2dRes.ok) {
          const startX = (state.flipStart && state.flipStart.x) || state.params[state.axisX];
          const startY = (state.flipStart && state.flipStart.y) || state.params[state.axisY];
          if (startX !== undefined && startX !== null && startY !== undefined && startY !== null) {
            req.flip_at_x = String(startX);
            req.flip_at_y = String(startY);
            req.targets = [state.flipTarget];
          }
        }
        filename = (state.graph.id || 'graphula') + '-atlas2d-3d.html';
      }
      const res = callWasm('graphula_wasm_export_html', req);
      if (!res || !res.ok) {
        alert('Export failed: ' + ((res && res.error) || 'unknown error'));
        return;
      }
      const blob = new Blob([res.html], { type: 'text/html;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = filename;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
    });

    // Field guide modal
    const modal = document.getElementById('guide-modal');
    document.getElementById('btn-guide').addEventListener('click', () => modal.classList.remove('hidden'));
    document.getElementById('btn-close-guide').addEventListener('click', () => modal.classList.add('hidden'));
    modal.addEventListener('click', (e) => { if (e.target === modal) modal.classList.add('hidden'); });

    window.addEventListener('resize', () => {
      drawRuleFlow(performance.now());
      redrawWebGL();
      if (state.activeView === 'cadence') drawCadenceCompare();
    });
  }

  function switchView(view) {
    state.activeView = view;
    document.querySelectorAll('.tab-btn').forEach((b) => {
      const active = b.dataset.view === view;
      b.classList.toggle('active', active);
      b.setAttribute('aria-selected', active ? 'true' : 'false');
    });
    document.querySelectorAll('.view-pane').forEach((p) => p.classList.toggle('active', p.id === 'view-' + view));
    renderInspector();
    if (view === 'flow') drawRuleFlow(performance.now());
    if (view === 'plane3d') {
      if (!state.scene3d) recomputePlane3D();
      requestAnimationFrame(redrawWebGL);
    }
    if (view === 'cadence') {
      if (!state.scene3d) recomputePlane3D();
      state.cadencePlan = buildCadencePlan(state.scene3d);
      state.cadenceT = 0;
      requestAnimationFrame(drawCadenceCompare);
    }
  }

  // Smooth animation loop for 3D Rule Flow pulses/orbit, Plane 3D turntable, and Cadence Compare
  let lastTickTs = 0;
  let cadenceHold = 0;
  function tick(ts) {
    const dt = lastTickTs ? Math.min(0.05, (ts - lastTickTs) * 0.001) : 0.016;
    lastTickTs = ts;
    if (state.activeView === 'flow' && state.topology) {
      if (state.flowCam.spin) state.flowCam.yaw += dt * 0.28;
      if (state.flowPulse || state.flowCam.spin) drawRuleFlow(ts);
    } else if (state.activeView === 'plane3d' && state.camSpin) {
      state.cam.yaw += dt * 0.35;
      redrawWebGL();
    } else if (state.activeView === 'cadence' && state.cadencePlaying && state.scene3d) {
      if (state.cadenceT < 1) {
        state.cadenceT = Math.min(1, state.cadenceT + dt * 0.11);
        cadenceHold = 0;
        drawCadenceCompare();
      } else {
        cadenceHold += dt;
        if (cadenceHold > 3.2) {
          state.cadenceT = 0;
          cadenceHold = 0;
        }
      }
    }
    requestAnimationFrame(tick);
  }

  // Boot Studio
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('DOMContentLoaded', async () => {
      initWebGL();
      wireEvents();
      const ok = await initWasm();
      const presets = window.GRAPHULA_PRESETS || [];
      if (ok && presets.length > 0) {
        loadGraphIntoStudio(presets[0].graph, presets[0]);
        const h = (window.location && window.location.hash || '').replace('#', '');
        if (['flow', 'plane3d', 'cadence', 'params'].includes(h)) switchView(h);
      }
      requestAnimationFrame(tick);
    });
  }

  if (typeof module !== 'undefined' && module.exports) {
    module.exports = {
      formatOutcome,
      inferNodeTypes,
      numericNodeIds,
      analyzeGraphTopology,
      isNodeActiveInEval,
      buildFlowEdges,
      buildSceneBuffers,
      buildAtlas2DScene,
      buildTune2DScene,
      buildCadencePlan,
      state,
    };
  }
})();
