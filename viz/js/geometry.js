import { ratToNum, fmtRat } from './wasm-bridge.js';

const PALETTE = [
  [0.22, 0.74, 0.97],
  [0.08, 0.72, 0.65],
  [0.51, 0.55, 0.97],
  [0.96, 0.62, 0.04],
  [0.98, 0.44, 0.52],
  [0.66, 0.33, 0.97],
  [0.20, 0.83, 0.60],
  [0.39, 0.40, 0.95],
];

function colorRamp(t) {
  const c = Math.max(0, Math.min(1, t));
  if (c < 0.35) {
    const u = c / 0.35;
    return [0.09 + 0.05 * u, 0.24 + 0.35 * u, 0.46 + 0.38 * u];
  }
  if (c < 0.72) {
    const u = (c - 0.35) / 0.37;
    return [0.14 + 0.08 * u, 0.59 + 0.24 * u, 0.84 - 0.24 * u];
  }
  const u = (c - 0.72) / 0.28;
  return [0.22 + 0.76 * u, 0.83 - 0.03 * u, 0.60 - 0.52 * u];
}

function triNormal(a, b, c) {
  const ux = b[0] - a[0], uy = b[1] - a[1], uz = b[2] - a[2];
  const vx = c[0] - a[0], vy = c[1] - a[1], vz = c[2] - a[2];
  let nx = uy * vz - uz * vy;
  let ny = uz * vx - ux * vz;
  let nz = ux * vy - uy * vx;
  if (ny < 0 && Math.abs(ny) > 1e-7) {
    nx = -nx; ny = -ny; nz = -nz;
  }
  const l = Math.hypot(nx, ny, nz) || 1;
  return [nx / l, ny / l, nz / l];
}

function createBuffers() {
  return {
    triPos: [], triNorm: [], triCol: [], triMeta: [],
    alphaPos: [], alphaNorm: [], alphaCol: [], alphaMeta: [],
    wallPos: [], wallCol: [],
    wirePos: [], wireCol: [],
    gridPos: [], gridCol: [],
    markerPos: [], markerCol: [],
    pickTris: [],
    labels: [],
    items: [],
  };
}

function finalizeBuffers(b) {
  return {
    triPos: new Float32Array(b.triPos),
    triNorm: new Float32Array(b.triNorm),
    triCol: new Float32Array(b.triCol),
    triMeta: new Float32Array(b.triMeta),
    alphaPos: new Float32Array(b.alphaPos),
    alphaNorm: new Float32Array(b.alphaNorm),
    alphaCol: new Float32Array(b.alphaCol),
    alphaMeta: new Float32Array(b.alphaMeta),
    wallPos: new Float32Array(b.wallPos),
    wallCol: new Float32Array(b.wallCol),
    wirePos: new Float32Array(b.wirePos),
    wireCol: new Float32Array(b.wireCol),
    gridPos: new Float32Array(b.gridPos),
    gridCol: new Float32Array(b.gridCol),
    markerPos: new Float32Array(b.markerPos),
    markerCol: new Float32Array(b.markerCol),
    pickTris: b.pickTris,
    labels: b.labels,
    items: b.items,
  };
}

function pushGrid(b) {
  for (let g = 0; g <= 8; g++) {
    const p = -0.7 + (1.4 * g) / 8;
    const gc = (g === 0 || g === 8) ? [0.30, 0.46, 0.68] : [0.10, 0.16, 0.27];
    b.gridPos.push(-0.7, -0.002, p, 0.7, -0.002, p);
    b.gridCol.push(...gc, ...gc);
    b.gridPos.push(p, -0.002, -0.7, p, -0.002, 0.7);
    b.gridCol.push(...gc, ...gc);
  }
}

function evalOutcomeAt(outObj, xNum, yNum, symLevels) {
  if (!outObj) return { z: 0, text: '0', status: 'none' };
  if (outObj.status === 'unresolved') {
    return { z: 0, text: `unresolved(${outObj.missing})`, status: 'unresolved' };
  }
  if (outObj.status === 'outsideScope') {
    return { z: 0, text: `outsideScope(${outObj.boundary})`, status: 'outsideScope' };
  }
  if (outObj.type === 'num') {
    const z = ratToNum(outObj.ax) * xNum + ratToNum(outObj.ay) * yNum + ratToNum(outObj.c);
    return { z, text: outObj.formula || '', status: 'num' };
  }
  if (outObj.type === 'sym') {
    const idx = symLevels.get(outObj.sym) ?? 0;
    return { z: idx + 1, text: `"${outObj.sym}"`, status: 'sym', sym: outObj.sym };
  }
  if (outObj.type === 'set') {
    const key = (outObj.tags || []).join(',');
    const idx = symLevels.get(key) ?? 0;
    return { z: idx + 1, text: `{${key}}`, status: 'set', sym: key };
  }
  return { z: 0, text: 'n/a', status: 'none' };
}

function buildSymLevels(regimes, zOutput) {
  const labels = new Set();
  for (const r of regimes) {
    const o = r.outputs && r.outputs[zOutput];
    if (!o) continue;
    if (o.type === 'sym') labels.add(o.sym);
    else if (o.type === 'set') labels.add((o.tags || []).join(','));
  }
  const sorted = [...labels].sort();
  return new Map(sorted.map((s, i) => [s, i]));
}

export function buildTerrainScene(atlas, zOutput, opt2d, flip2d, opts = {}) {
  const b = createBuffers();
  pushGrid(b);

  const zScale = opts.zScale ?? 1.0;
  const xLo = ratToNum(atlas.x_lo), xHi = ratToNum(atlas.x_hi);
  const yLo = ratToNum(atlas.y_lo), yHi = ratToNum(atlas.y_hi);
  const xSpan = Math.max(1e-9, xHi - xLo);
  const ySpan = Math.max(1e-9, yHi - yLo);
  const worldX = (x) => ((x - xLo) / xSpan - 0.5) * 1.4;
  const worldZ = (y) => (0.5 - (y - yLo) / ySpan) * 1.4;

  const symLevels = buildSymLevels(atlas.regimes || [], zOutput);
  let zMin = Infinity, zMax = -Infinity;
  const regimeHeights = [];

  for (const r of atlas.regimes || []) {
    const outObj = r.outputs && r.outputs[zOutput];
    const verts = (r.vertices || []).map((v) => {
      const vx = ratToNum(v.x), vy = ratToNum(v.y);
      const ev = evalOutcomeAt(outObj, vx, vy, symLevels);
      if (ev.z < zMin) zMin = ev.z;
      if (ev.z > zMax) zMax = ev.z;
      return { vx, vy, z: ev.z };
    });
    const wx = ratToNum(r.witness[0]), wy = ratToNum(r.witness[1]);
    const wEv = evalOutcomeAt(outObj, wx, wy, symLevels);
    if (wEv.z < zMin) zMin = wEv.z;
    if (wEv.z > zMax) zMax = wEv.z;
    regimeHeights.push({ r, outObj, verts, wz: wEv.z, status: wEv.status, sym: wEv.sym });
  }

  if (!Number.isFinite(zMin)) { zMin = 0; zMax = 1; }
  const zSpan = Math.max(1e-9, zMax - zMin);
  const mapY = (z) => (0.04 + 0.68 * ((z - zMin) / zSpan)) * zScale;

  for (let i = 0; i < regimeHeights.length; i++) {
    const item = regimeHeights[i];
    const { r, outObj, verts, wz, status } = item;
    const pts = verts.map((v) => [worldX(v.vx), mapY(v.z), worldZ(v.vy)]);
    let col;
    if (status === 'unresolved') col = [0.78, 0.56, 0.16];
    else if (status === 'outsideScope') col = [0.42, 0.24, 0.34];
    else if (status === 'sym' || status === 'set') col = PALETTE[i % PALETTE.length];
    else col = colorRamp((wz - zMin) / zSpan);

    for (let k = 1; k + 1 < pts.length; k++) {
      const n = triNormal(pts[0], pts[k], pts[k + 1]);
      b.triPos.push(...pts[0], ...pts[k], ...pts[k + 1]);
      b.triNorm.push(...n, ...n, ...n);
      b.triCol.push(...col, ...col, ...col);
      b.triMeta.push(i, i, i);
      b.pickTris.push({ a: pts[0], b: pts[k], c: pts[k + 1], idx: i });
    }
    const wc = i === opts.selectedIdx ? [0.98, 0.80, 0.08] : [0.85, 0.94, 1.0];
    for (let k = 0; k < pts.length; k++) {
      const p0 = pts[k], p1 = pts[(k + 1) % pts.length];
      b.wirePos.push(p0[0], p0[1] + 0.002, p0[2], p1[0], p1[1] + 0.002, p1[2]);
      b.wireCol.push(...wc, ...wc);
      b.gridPos.push(p0[0], 0.0, p0[2], p1[0], 0.0, p1[2]);
      b.gridCol.push(0.18, 0.28, 0.44, 0.18, 0.28, 0.44);
    }

    b.items.push({
      kind: 'regime',
      index: r.index,
      status,
      zLabel: zOutput,
      formula: (r.formulas && r.formulas[zOutput]) || 'n/a',
      witness: `(${fmtRat(r.witness[0])}, ${fmtRat(r.witness[1])})`,
      atWitness: outObj?.at_witness?.status === 'determined'
        ? (outObj.at_witness.type === 'num' ? fmtRat(outObj.at_witness.value) : (outObj.at_witness.sym || JSON.stringify(outObj.at_witness.tags || [])))
        : (outObj?.at_witness?.status || 'n/a'),
      slopeX: outObj?.slope_x != null ? fmtRat(outObj.slope_x) : 'n/a',
      slopeY: outObj?.slope_y != null ? fmtRat(outObj.slope_y) : 'n/a',
      area: fmtRat(r.area),
      areaFrac: `${(ratToNum(r.area_fraction) * 100).toFixed(2)}% (exact: ${r.area_fraction})`,
      formulas: r.formulas || {},
      branches: r.active_branches || [],
      citations: r.citations || [],
      opt2d: opt2d?.best || null,
      flip2d: flip2d?.best ? { start: opts.flipStart, ...flip2d.best } : null,
    });
  }

  for (const adj of atlas.adjacencies || []) {
    const lr = regimeHeights[adj.left_regime];
    const rr = regimeHeights[adj.right_regime];
    if (!lr || !rr) continue;
    const p0x = ratToNum(adj.edge[0].x), p0y = ratToNum(adj.edge[0].y);
    const p1x = ratToNum(adj.edge[1].x), p1y = ratToNum(adj.edge[1].y);
    const zl0 = evalOutcomeAt(lr.outObj, p0x, p0y, symLevels).z;
    const zl1 = evalOutcomeAt(lr.outObj, p1x, p1y, symLevels).z;
    const zr0 = evalOutcomeAt(rr.outObj, p0x, p0y, symLevels).z;
    const zr1 = evalOutcomeAt(rr.outObj, p1x, p1y, symLevels).z;
    const hasStep = Math.abs(zl0 - zr0) > 1e-8 || Math.abs(zl1 - zr1) > 1e-8;
    const wc = adj.kind === 'cliff' ? [0.98, 0.44, 0.52] : adj.kind === 'label_flip' ? [0.75, 0.52, 0.99] : [0.22, 0.74, 0.97];
    const x0 = worldX(p0x), z0 = worldZ(p0y);
    const x1 = worldX(p1x), z1 = worldZ(p1y);
    const yl0 = mapY(zl0), yl1 = mapY(zl1), yr0 = mapY(zr0), yr1 = mapY(zr1);
    if (hasStep) {
      b.wallPos.push(x0, yl0, z0, x1, yl1, z1, x1, yr1, z1);
      b.wallPos.push(x0, yl0, z0, x1, yr1, z1, x0, yr0, z0);
      for (let q = 0; q < 6; q++) b.wallCol.push(...wc);
    }
    const top0 = Math.max(yl0, yr0) + 0.004, top1 = Math.max(yl1, yr1) + 0.004;
    b.wirePos.push(x0, top0, z0, x1, top1, z1);
    b.wireCol.push(...wc, ...wc);
  }

  if (opt2d && opt2d.best) {
    const ox = worldX(ratToNum(opt2d.best.optimal_at.x));
    const oz = worldZ(ratToNum(opt2d.best.optimal_at.y));
    const reg = regimeHeights[opt2d.best.regime_index];
    const oy = mapY(reg ? evalOutcomeAt(reg.outObj, ratToNum(opt2d.best.optimal_at.x), ratToNum(opt2d.best.optimal_at.y), symLevels).z : zMax);
    b.wirePos.push(ox, 0, oz, ox, oy + 0.24, oz);
    b.wireCol.push(0.98, 0.80, 0.08, 0.98, 0.80, 0.08);
    b.markerPos.push(ox, oy + 0.25, oz);
    b.markerCol.push(0.98, 0.80, 0.08);
  }

  if (flip2d && flip2d.best && opts.flipStart) {
    const sxNum = ratToNum(opts.flipStart.x), syNum = ratToNum(opts.flipStart.y);
    const txNum = ratToNum(flip2d.best.target_x), tyNum = ratToNum(flip2d.best.target_y);
    const regT = regimeHeights[0];
    const syVal = regT ? evalOutcomeAt(regT.outObj, sxNum, syNum, symLevels).z : zMin;
    const tyVal = regT ? evalOutcomeAt(regT.outObj, txNum, tyNum, symLevels).z : zMax;
    const sx = worldX(sxNum), sz = worldZ(syNum), sy = mapY(syVal);
    const tx = worldX(txNum), tz = worldZ(tyNum), ty = mapY(tyVal);
    for (let s = 0; s < 24; s++) {
      const t0 = s / 24, t1 = (s + 1) / 24;
      const a0 = Math.sin(t0 * Math.PI) * 0.24, a1 = Math.sin(t1 * Math.PI) * 0.24;
      b.wirePos.push(
        sx + (tx - sx) * t0, sy + (ty - sy) * t0 + a0, sz + (tz - sz) * t0,
        sx + (tx - sx) * t1, sy + (ty - sy) * t1 + a1, sz + (tz - sz) * t1
      );
      b.wireCol.push(0.20, 0.83, 0.60, 0.20, 0.83, 0.60);
    }
    b.markerPos.push(sx, sy + 0.03, sz, tx, ty + 0.03, tz);
    b.markerCol.push(0.98, 0.44, 0.52, 0.20, 0.83, 0.60);
  }

  b.labels.push(
    { p: [0, -0.02, 0.86], text: `${atlas.axis_x} [${atlas.x_lo} .. ${atlas.x_hi}]`, title: true },
    { p: [-0.88, -0.02, 0], text: `${atlas.axis_y} [${atlas.y_lo} .. ${atlas.y_hi}]`, title: true },
    { p: [-0.74, 0.72 * zScale, -0.72], text: `${zOutput} [${zMin.toFixed(1)} .. ${zMax.toFixed(1)}]`, title: true }
  );

  return finalizeBuffers(b);
}

export function buildTuningPlateauScene(tune2d, metricKey = 'f1', opts = {}) {
  const b = createBuffers();
  pushGrid(b);

  const zScale = opts.zScale ?? 1.0;
  const xLo = ratToNum(tune2d.x_lo), xHi = ratToNum(tune2d.x_hi);
  const yLo = ratToNum(tune2d.y_lo), yHi = ratToNum(tune2d.y_hi);
  const xSpan = Math.max(1e-9, xHi - xLo);
  const ySpan = Math.max(1e-9, yHi - yLo);
  const worldX = (x) => ((x - xLo) / xSpan - 0.5) * 1.4;
  const worldZ = (y) => (0.5 - (y - yLo) / ySpan) * 1.4;

  const cells = tune2d.cells || [];
  const bestIdx = tune2d.best?.index;
  const bestRegCells = new Set(tune2d.best_region?.cells || []);
  const cellToRegion = new Map();
  const regionById = new Map();
  for (const reg of tune2d.regions || []) {
    regionById.set(reg.index, reg);
    for (const cid of reg.cells || []) cellToRegion.set(cid, reg.index);
  }

  const maxCost = Math.max(1, ...cells.map((c) => ratToNum(c.weighted_cost)));
  const metricVal = (c) => {
    if (metricKey === 'cost') return Math.max(0.02, (maxCost - ratToNum(c.weighted_cost)) / maxCost);
    return Math.max(0.02, ratToNum(c[metricKey]));
  };

  for (let i = 0; i < cells.length; i++) {
    const c = cells[i];
    const rawH = metricVal(c);
    const h = (0.04 + 0.68 * rawH) * zScale;
    const ptsTop = c.vertices.map((v) => [worldX(ratToNum(v.x)), h, worldZ(ratToNum(v.y))]);
    const ptsBot = c.vertices.map((v) => [worldX(ratToNum(v.x)), 0.0, worldZ(ratToNum(v.y))]);

    const isBest = c.index === bestIdx;
    const inBestReg = bestRegCells.has(c.index);
    const regId = cellToRegion.get(c.index) ?? c.index;
    let col;
    if (isBest) col = [0.98, 0.80, 0.08];
    else if (inBestReg) col = [0.92, 0.68, 0.14];
    else if (!c.feasible) col = [0.24, 0.28, 0.36];
    else col = colorRamp(rawH);

    for (let k = 1; k + 1 < ptsTop.length; k++) {
      const n = triNormal(ptsTop[0], ptsTop[k], ptsTop[k + 1]);
      b.triPos.push(...ptsTop[0], ...ptsTop[k], ...ptsTop[k + 1]);
      b.triNorm.push(...n, ...n, ...n);
      b.triCol.push(...col, ...col, ...col);
      b.triMeta.push(i, i, i);
      b.pickTris.push({ a: ptsTop[0], b: ptsTop[k], c: ptsTop[k + 1], idx: i });
    }

    const sideCol = [col[0] * 0.68, col[1] * 0.68, col[2] * 0.68];
    for (let k = 0; k < ptsTop.length; k++) {
      const nk = (k + 1) % ptsTop.length;
      const n1 = triNormal(ptsBot[k], ptsBot[nk], ptsTop[nk]);
      b.triPos.push(...ptsBot[k], ...ptsBot[nk], ...ptsTop[nk]);
      b.triNorm.push(...n1, ...n1, ...n1);
      b.triCol.push(...sideCol, ...sideCol, ...sideCol);
      b.triMeta.push(i, i, i);

      const n2 = triNormal(ptsBot[k], ptsTop[nk], ptsTop[k]);
      b.triPos.push(...ptsBot[k], ...ptsTop[nk], ...ptsTop[k]);
      b.triNorm.push(...n2, ...n2, ...n2);
      b.triCol.push(...sideCol, ...sideCol, ...sideCol);
      b.triMeta.push(i, i, i);

      const wc = i === opts.selectedIdx ? [0.98, 0.80, 0.08] : [0.76, 0.88, 1.0];
      b.wirePos.push(ptsTop[k][0], h + 0.002, ptsTop[k][2], ptsTop[nk][0], h + 0.002, ptsTop[nk][2]);
      b.wireCol.push(...wc, ...wc);
    }

    const reg = regionById.get(regId);
    const boundaryFlips = [];
    for (const bd of reg?.boundaries || []) {
      const changes = (bd.changes || []).slice(0, 5).map((ch) => `${ch.id}: ${ch.from}→${ch.to}`);
      boundaryFlips.push(`#R${bd.neighbor}: ${changes.join(', ')}`);
    }

    b.items.push({
      kind: 'tuneCell',
      index: c.index,
      region: regId,
      isBest,
      inBestReg,
      feasible: c.feasible,
      witness: `(${fmtRat(c.witness.x)}, ${fmtRat(c.witness.y)})`,
      f1: c.f1 != null ? `${(ratToNum(c.f1) * 100).toFixed(2)}% (exact: ${c.f1})` : 'n/a',
      precision: c.precision != null ? `${(ratToNum(c.precision) * 100).toFixed(2)}%` : 'n/a',
      recall: c.recall != null ? `${(ratToNum(c.recall) * 100).toFixed(2)}%` : 'n/a',
      fpr: c.fpr != null ? `${(ratToNum(c.fpr) * 100).toFixed(2)}%` : 'n/a',
      accuracy: c.accuracy != null ? `${(ratToNum(c.accuracy) * 100).toFixed(2)}%` : 'n/a',
      cost: fmtRat(c.weighted_cost),
      counts: `TP=${c.tp} FP=${c.fp} TN=${c.tn} FN=${c.fn} (unres=${c.unresolved}, oos=${c.outside_scope})`,
      areaFrac: `${(ratToNum(c.area_fraction) * 100).toFixed(2)}%`,
      boundaryFlips,
      plateauFrac: `${(ratToNum(tune2d.optimal_area_fraction) * 100).toFixed(2)}% (${tune2d.regions_count} regions)`,
    });
  }

  if (tune2d.best) {
    const ox = worldX(ratToNum(tune2d.best.witness.x));
    const oz = worldZ(ratToNum(tune2d.best.witness.y));
    const oy = (0.04 + 0.68 * metricVal(tune2d.best)) * zScale;
    b.wirePos.push(ox, 0, oz, ox, oy + 0.24, oz);
    b.wireCol.push(0.98, 0.80, 0.08, 0.98, 0.80, 0.08);
    b.markerPos.push(ox, oy + 0.25, oz);
    b.markerCol.push(0.98, 0.80, 0.08);
  }

  b.labels.push(
    { p: [0, -0.02, 0.86], text: `${tune2d.axis_x} [${tune2d.x_lo} .. ${tune2d.x_hi}]`, title: true },
    { p: [-0.88, -0.02, 0], text: `${tune2d.axis_y} [${tune2d.y_lo} .. ${tune2d.y_hi}]`, title: true },
    { p: [-0.74, 0.72 * zScale, -0.72], text: metricKey.toUpperCase(), title: true }
  );

  return finalizeBuffers(b);
}

export function buildStackedSlicesScene(slices, wAxis, colorOutput, opts = {}) {
  const b = createBuffers();
  pushGrid(b);
  if (!slices || slices.length === 0) return finalizeBuffers(b);

  const spread = opts.sliceSpread ?? 0.9;
  const activeSlice = opts.activeSlice ?? Math.floor(slices.length / 2);
  const firstAtlas = slices[0].atlas;
  const xLo = ratToNum(firstAtlas.x_lo), xHi = ratToNum(firstAtlas.x_hi);
  const yLo = ratToNum(firstAtlas.y_lo), yHi = ratToNum(firstAtlas.y_hi);
  const xSpan = Math.max(1e-9, xHi - xLo);
  const ySpan = Math.max(1e-9, yHi - yLo);
  const worldX = (x) => ((x - xLo) / xSpan - 0.5) * 1.4;
  const worldZ = (y) => (0.5 - (y - yLo) / ySpan) * 1.4;

  const allLabels = new Set();
  for (const s of slices) {
    for (const r of s.atlas.regimes || []) {
      const o = r.outputs && r.outputs[colorOutput];
      if (o?.type === 'sym') allLabels.add(o.sym);
    }
  }
  const symMap = new Map([...allLabels].sort().map((k, idx) => [k, idx]));

  let itemIdx = 0;
  for (let si = 0; si < slices.length; si++) {
    const sl = slices[si];
    const yHeight = (0.06 + (si / Math.max(1, slices.length - 1)) * 0.82) * spread;
    const isActive = si === activeSlice;
    for (let ri = 0; ri < (sl.atlas.regimes || []).length; ri++) {
      const r = sl.atlas.regimes[ri];
      const o = r.outputs && r.outputs[colorOutput];
      let col;
      if (o?.status === 'unresolved') col = [0.78, 0.56, 0.16];
      else if (o?.status === 'outsideScope') col = [0.42, 0.24, 0.34];
      else if (o?.type === 'sym') col = PALETTE[(symMap.get(o.sym) ?? 0) % PALETTE.length];
      else col = colorRamp(si / Math.max(1, slices.length - 1));

      const pts = r.vertices.map((v) => [worldX(ratToNum(v.x)), yHeight, worldZ(ratToNum(v.y))]);
      const targetTri = isActive ? b.triPos : b.alphaPos;
      const targetNorm = isActive ? b.triNorm : b.alphaNorm;
      const targetCol = isActive ? b.triCol : b.alphaCol;
      const targetMeta = isActive ? b.triMeta : b.alphaMeta;

      for (let k = 1; k + 1 < pts.length; k++) {
        const n = triNormal(pts[0], pts[k], pts[k + 1]);
        targetTri.push(...pts[0], ...pts[k], ...pts[k + 1]);
        targetNorm.push(...n, ...n, ...n);
        targetCol.push(...col, ...col, ...col);
        targetMeta.push(itemIdx, itemIdx, itemIdx);
        b.pickTris.push({ a: pts[0], b: pts[k], c: pts[k + 1], idx: itemIdx });
      }
      const wc = isActive ? [0.98, 0.80, 0.08] : [0.45, 0.65, 0.88];
      for (let k = 0; k < pts.length; k++) {
        const p0 = pts[k], p1 = pts[(k + 1) % pts.length];
        b.wirePos.push(p0[0], yHeight + 0.002, p0[2], p1[0], yHeight + 0.002, p1[2]);
        b.wireCol.push(...wc, ...wc);
      }

      b.items.push({
        kind: 'slice',
        sliceIdx: si,
        wAxis,
        wVal: sl.wVal,
        index: r.index,
        zLabel: colorOutput,
        formula: (r.formulas && r.formulas[colorOutput]) || 'n/a',
        witness: `(${fmtRat(r.witness[0])}, ${fmtRat(r.witness[1])})`,
        areaFrac: `${(ratToNum(r.area_fraction) * 100).toFixed(2)}%`,
        branches: r.active_branches || [],
        citations: r.citations || [],
      });
      itemIdx++;
    }
  }

  b.labels.push(
    { p: [0, -0.02, 0.86], text: `${firstAtlas.axis_x} [${firstAtlas.x_lo} .. ${firstAtlas.x_hi}]`, title: true },
    { p: [-0.88, -0.02, 0], text: `${firstAtlas.axis_y} [${firstAtlas.y_lo} .. ${firstAtlas.y_hi}]`, title: true },
    { p: [-0.74, 0.88 * spread, -0.72], text: `${wAxis} = ${slices[activeSlice]?.wVal ?? ''}`, title: true }
  );

  return finalizeBuffers(b);
}
