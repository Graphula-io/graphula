import { GraphulaWasm, ratToNum } from './wasm-bridge.js';
import { Engine3D } from './engine3d.js';
import { buildTerrainScene, buildTuningPlateauScene, buildStackedSlicesScene } from './geometry.js';
import { PRESETS } from './presets.js';

const el = (id) => document.getElementById(id);

function make(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = String(text);
  return n;
}

class StudioApp {
  constructor() {
    this.wasm = null;
    this.fixtures = new Map();
    this.activePreset = null;
    this.runtime = null;
    this.lastScene = null;
    this.lastRaw = null;
    this.selectedIdx = 0;
    this.debounceTimer = null;

    this.engine = new Engine3D(el('glCanvas'), el('labelsLayer'), (idx) => {
      this.selectedIdx = idx;
      this.engine.setSelected(idx);
      this.renderInspector(idx);
    });
  }

  toast(msg, isErr = false) {
    const t = el('statusToast');
    t.textContent = msg;
    t.hidden = false;
    t.style.borderColor = isErr ? 'rgba(251,113,133,0.7)' : 'rgba(56,189,248,0.5)';
    clearTimeout(this._toastTimer);
    this._toastTimer = setTimeout(() => { t.hidden = true; }, 3800);
  }

  async init() {
    this.renderPresetTabs();
    this.bindToolbar();
    this.bindDropUpload();
    try {
      this.wasm = await GraphulaWasm.load('assets/graphula_ffi.wasm');
      await this.selectPreset(PRESETS[0].id);
    } catch (err) {
      el('subtitleText').textContent = `Error: ${err.message}`;
      this.toast(err.message, true);
    }
  }

  async loadText(path) {
    if (this.fixtures.has(path)) return this.fixtures.get(path);
    const resp = await fetch(path);
    if (!resp.ok) throw new Error(`Failed to fetch ${path} (${resp.status})`);
    const txt = await resp.text();
    this.fixtures.set(path, txt);
    return txt;
  }

  renderPresetTabs() {
    const nav = el('presetTabs');
    nav.replaceChildren();
    for (const p of PRESETS) {
      const btn = make('button', 'preset-tab', p.label);
      btn.type = 'button';
      btn.dataset.id = p.id;
      btn.onclick = () => this.selectPreset(p.id);
      nav.appendChild(btn);
    }
  }

  bindToolbar() {
    el('btnCamIso').onclick = () => { this.engine.setCameraPreset('iso'); this._setCamBtn('btnCamIso'); };
    el('btnCamTop').onclick = () => { this.engine.setCameraPreset('top'); this._setCamBtn('btnCamTop'); };
    el('btnCamCliff').onclick = () => { this.engine.setCameraPreset('cliff'); this._setCamBtn('btnCamCliff'); };
    el('btnSpin').onclick = (e) => {
      const next = !this.engine.options.spin;
      this.engine.setOptions({ spin: next });
      e.target.classList.toggle('active', next);
    };
    el('btnWire').onclick = (e) => {
      const next = !this.engine.options.showWire;
      this.engine.setOptions({ showWire: next });
      e.target.classList.toggle('active', next);
    };
    el('btnContour').onclick = (e) => {
      const next = !this.engine.options.showContour;
      this.engine.setOptions({ showContour: next });
      e.target.classList.toggle('active', next);
    };
    el('btnFootprint').onclick = (e) => {
      const next = !this.engine.options.showFootprint;
      this.engine.setOptions({ showFootprint: next });
      e.target.classList.toggle('active', next);
    };
    el('btnExport3D').onclick = () => this.exportStandalone3D();

    window.addEventListener('keydown', (e) => {
      if (e.target && ['INPUT', 'SELECT', 'TEXTAREA'].includes(e.target.tagName)) return;
      if (e.key === '1' || e.key === 'r' || e.key === 'R') el('btnCamIso').click();
      else if (e.key === '2') el('btnCamTop').click();
      else if (e.key === '3') el('btnCamCliff').click();
      else if (e.key === 'w' || e.key === 'W') el('btnWire').click();
      else if (e.key === 'c' || e.key === 'C') el('btnContour').click();
      else if (e.key === ' ') { e.preventDefault(); el('btnSpin').click(); }
    });
  }

  _setCamBtn(activeId) {
    for (const id of ['btnCamIso', 'btnCamTop', 'btnCamCliff']) {
      el(id).classList.toggle('active', id === activeId);
    }
  }

  bindDropUpload() {
    const input = el('customJsonInput');
    const wrap = el('viewportWrap');
    const banner = el('dropBanner');
    const loadCustom = async (file) => {
      try {
        const text = await file.text();
        const graph = JSON.parse(text);
        const val = this.wasm.validate(graph);
        const bounded = (graph.params || []).filter((p) => p.min != null && p.max != null);
        if (bounded.length < 2) {
          throw new Error('Custom 3D graph needs at least 2 bounded parameters (with min and max)');
        }
        const outputs = (graph.nodes || []).map((n) => n.id);
        const circs = {};
        for (const c of graph.circumstances || []) {
          circs[c.name] = c.default ?? c.values?.[0] ?? '';
        }
        const customPreset = {
          id: 'custom',
          label: graph.id || 'Custom Graph',
          mode: 'terrain',
          badge: `CUSTOM (${val.nodes} NODES)`,
          description: graph.description || `Custom graphula/v1 graph loaded from ${file.name}.`,
          axisX: bounded[0].name,
          axisY: bounded[1].name,
          zOutputs: outputs,
          zOutput: outputs[outputs.length - 1] || outputs[0],
          circumstances: circs,
          params: {},
        };
        await this.activatePresetObject(customPreset, graph, null);
        this.toast(`Loaded ${graph.id} (${bounded.length} bounded params)`);
      } catch (err) {
        this.toast(err.message, true);
      }
    };
    input.onchange = (e) => {
      if (e.target.files?.[0]) loadCustom(e.target.files[0]);
      input.value = '';
    };
    wrap.addEventListener('dragover', (e) => { e.preventDefault(); banner.hidden = false; });
    wrap.addEventListener('dragleave', () => { banner.hidden = true; });
    wrap.addEventListener('drop', (e) => {
      e.preventDefault();
      banner.hidden = true;
      if (e.dataTransfer.files?.[0]) loadCustom(e.dataTransfer.files[0]);
    });
  }

  async selectPreset(id) {
    const preset = PRESETS.find((p) => p.id === id);
    if (!preset) return;
    for (const b of el('presetTabs').children) {
      b.classList.toggle('active', b.dataset.id === id);
    }
    const graphText = await this.loadText(preset.graphFile);
    const graph = JSON.parse(graphText);
    const jsonl = preset.jsonlFile ? await this.loadText(preset.jsonlFile) : null;
    await this.activatePresetObject(preset, graph, jsonl);
  }

  async activatePresetObject(preset, graph, jsonl) {
    this.activePreset = preset;
    this.selectedIdx = 0;
    this.engine.setSelected(0);
    this.runtime = {
      graph,
      jsonl,
      axisX: preset.axisX,
      axisY: preset.axisY,
      zOutput: preset.zOutput,
      metric: preset.metric || 'f1',
      circumstances: { ...(preset.circumstances || {}) },
      params: { ...(preset.params || {}) },
      flipAtX: preset.flip?.atX ?? 75,
      flipAtY: preset.flip?.atY ?? 20,
      sliceCount: preset.sliceCount ?? 7,
      activeSlice: preset.activeSlice ?? 3,
      zScale: 1.0,
      sliceSpread: 0.9,
    };
    el('modePill').textContent = preset.badge;
    this.renderControls();
    this.recompute();
  }

  scheduleRecompute() {
    clearTimeout(this.debounceTimer);
    this.debounceTimer = setTimeout(() => this.recompute(), 28);
  }

  renderControls() {
    const body = el('controlsBody');
    body.replaceChildren();
    const { graph } = this.runtime;
    const p = this.activePreset;

    const descCard = make('div', 'ctrl-card');
    descCard.appendChild(make('div', 'ctrl-title', graph.title || graph.id));
    descCard.appendChild(make('p', 'preset-desc', p.description));
    body.appendChild(descCard);

    // Axis & elevation / metric card
    const axCard = make('div', 'ctrl-card');
    axCard.appendChild(make('div', 'ctrl-title', 'Space Axes & Elevation'));
    const bounded = (graph.params || []).filter((x) => x.min != null && x.max != null);
    if (p.mode !== 'tune2d') {
      axCard.appendChild(this._selectField('X Axis', bounded.map((x) => x.name), this.runtime.axisX, (val) => {
        this.runtime.axisX = val;
        this.renderControls();
        this.recompute();
      }));
      axCard.appendChild(this._selectField('Y Axis', bounded.map((x) => x.name), this.runtime.axisY, (val) => {
        this.runtime.axisY = val;
        this.renderControls();
        this.recompute();
      }));
    }
    if (p.mode === 'terrain') {
      const zOpts = p.zOutputs || (graph.nodes || []).map((n) => n.id);
      axCard.appendChild(this._selectField('Z Elevation', zOpts, this.runtime.zOutput, (val) => {
        this.runtime.zOutput = val;
        this.rebuildGeometryOnly();
      }));
    } else if (p.mode === 'tune2d') {
      axCard.appendChild(this._selectField('Plateau Metric', ['f1', 'precision', 'recall', 'accuracy', 'cost'], this.runtime.metric, (val) => {
        this.runtime.metric = val;
        this.rebuildGeometryOnly();
      }));
    } else if (p.mode === 'slices') {
      axCard.appendChild(this._rangeField('Active Slice', 0, this.runtime.sliceCount - 1, 1, this.runtime.activeSlice, (v) => {
        this.runtime.activeSlice = Number(v);
        this.rebuildGeometryOnly();
      }));
      axCard.appendChild(this._rangeField('Slice Spread', 0.4, 1.5, 0.05, this.runtime.sliceSpread, (v) => {
        this.runtime.sliceSpread = Number(v);
        this.rebuildGeometryOnly();
      }));
    }
    if (p.mode !== 'slices') {
      axCard.appendChild(this._rangeField('Z Scale', 0.25, 2.4, 0.05, this.runtime.zScale, (v) => {
        this.runtime.zScale = Number(v);
        this.rebuildGeometryOnly();
      }));
    }
    body.appendChild(axCard);

    // Flip start point controls if counterfactual preset
    if (p.flip) {
      const flipCard = make('div', 'ctrl-card');
      flipCard.appendChild(make('div', 'ctrl-title', 'Counterfactual Start Point'));
      flipCard.appendChild(this._rangeField(this.runtime.axisX, 0, 100, 1, this.runtime.flipAtX, (v) => {
        this.runtime.flipAtX = Number(v);
        this.scheduleRecompute();
      }));
      flipCard.appendChild(this._rangeField(this.runtime.axisY, 0, 100, 1, this.runtime.flipAtY, (v) => {
        this.runtime.flipAtY = Number(v);
        this.scheduleRecompute();
      }));
      body.appendChild(flipCard);
    }

    // Circumstances
    if ((graph.circumstances || []).length > 0 && p.mode !== 'tune2d') {
      const cCard = make('div', 'ctrl-card');
      cCard.appendChild(make('div', 'ctrl-title', 'Discrete Circumstances'));
      for (const c of graph.circumstances) {
        const fld = make('div', 'field');
        fld.appendChild(make('div', 'field-row', c.name));
        const pills = make('div', 'seg-pills');
        const cur = this.runtime.circumstances[c.name] ?? c.default ?? c.values[0];
        for (const val of c.values) {
          const btn = make('button', `seg-pill${val === cur ? ' active' : ''}`, val);
          btn.type = 'button';
          btn.onclick = () => {
            this.runtime.circumstances[c.name] = val;
            for (const sib of pills.children) sib.classList.toggle('active', sib.textContent === val);
            this.recompute();
          };
          pills.appendChild(btn);
        }
        fld.appendChild(pills);
        cCard.appendChild(fld);
      }
      body.appendChild(cCard);
    }

    // Fixed off-axis sliders
    const offAxis = bounded.filter((pm) => {
      if (pm.name === this.runtime.axisX || pm.name === this.runtime.axisY) return false;
      if (p.mode === 'slices' && pm.name === p.wAxis) return false;
      return p.mode !== 'tune2d';
    });
    if (offAxis.length > 0) {
      const pCard = make('div', 'ctrl-card');
      pCard.appendChild(make('div', 'ctrl-title', 'Anchored Parameters'));
      for (const pm of offAxis.slice(0, 6)) {
        const minN = ratToNum(pm.min), maxN = ratToNum(pm.max);
        const cur = ratToNum(this.runtime.params[pm.name] ?? pm.default ?? pm.min);
        const step = Math.max(1, Math.round((maxN - minN) / 100));
        pCard.appendChild(this._rangeField(pm.name, minN, maxN, step, cur, (v) => {
          this.runtime.params[pm.name] = String(Math.round(Number(v)));
          this.scheduleRecompute();
        }));
      }
      body.appendChild(pCard);
    }
  }

  _selectField(label, options, value, onChange) {
    const wrap = make('div', 'field');
    wrap.appendChild(make('div', 'field-row', label));
    const sel = document.createElement('select');
    for (const o of options) {
      const opt = document.createElement('option');
      opt.value = o;
      opt.textContent = o;
      if (o === value) opt.selected = true;
      sel.appendChild(opt);
    }
    sel.onchange = () => onChange(sel.value);
    wrap.appendChild(sel);
    return wrap;
  }

  _rangeField(label, min, max, step, value, onInput) {
    const wrap = make('div', 'field');
    const row = make('div', 'field-row');
    row.appendChild(make('span', '', label));
    const valEl = make('span', 'field-val', String(value));
    row.appendChild(valEl);
    const inp = document.createElement('input');
    inp.type = 'range';
    inp.min = String(min);
    inp.max = String(max);
    inp.step = String(step);
    inp.value = String(value);
    inp.oninput = () => {
      valEl.textContent = inp.value;
      onInput(inp.value);
    };
    wrap.appendChild(row);
    wrap.appendChild(inp);
    return wrap;
  }

  recompute() {
    if (!this.wasm || !this.runtime) return;
    const t0 = performance.now();
    try {
      const p = this.activePreset;
      const rt = this.runtime;
      if (p.mode === 'terrain') {
        const outputs = p.zOutputs || (rt.graph.nodes || []).map((n) => n.id);
        const atlas = this.wasm.atlas2d({
          graph: rt.graph,
          axis_x: rt.axisX,
          axis_y: rt.axisY,
          circumstances: rt.circumstances,
          params: rt.params,
          outputs,
        });
        let opt2d = null;
        if (p.opt) {
          opt2d = this.wasm.optimize2d({
            graph: rt.graph,
            axis_x: rt.axisX,
            axis_y: rt.axisY,
            objective: p.opt.objective,
            direction: p.opt.direction,
            circumstances: rt.circumstances,
            params: rt.params,
            outputs,
          });
        }
        let flip2d = null;
        if (p.flip) {
          flip2d = this.wasm.flip2d({
            graph: rt.graph,
            axis_x: rt.axisX,
            axis_y: rt.axisY,
            at_x: String(rt.flipAtX),
            at_y: String(rt.flipAtY),
            weight_x: p.flip.weightX,
            weight_y: p.flip.weightY,
            step: p.flip.step,
            targets: p.flip.targets,
            circumstances: rt.circumstances,
            params: rt.params,
            outputs,
          });
        }
        this.lastRaw = { mode: 'terrain', atlas, opt2d, flip2d };
      } else if (p.mode === 'tune2d') {
        const tune2d = this.wasm.tune2d({
          graph: rt.graph,
          axis_x: rt.axisX,
          axis_y: rt.axisY,
          output: p.output,
          positive: p.positive,
          objective: 'f1',
          jsonl: rt.jsonl,
        });
        this.lastRaw = { mode: 'tune2d', tune2d };
      } else if (p.mode === 'slices') {
        const slices = [];
        for (let s = 0; s < rt.sliceCount; s++) {
          const wVal = Math.round(p.wMin + ((p.wMax - p.wMin) * s) / Math.max(1, rt.sliceCount - 1));
          const atlas = this.wasm.atlas2d({
            graph: rt.graph,
            axis_x: rt.axisX,
            axis_y: rt.axisY,
            circumstances: rt.circumstances,
            params: { ...rt.params, [p.wAxis]: String(wVal) },
            outputs: [rt.zOutput],
          });
          slices.push({ wVal: String(wVal), atlas });
        }
        this.lastRaw = { mode: 'slices', slices, wAxis: p.wAxis };
      }
      const dt = (performance.now() - t0).toFixed(1);
      el('perfBadge').textContent = `WASM ${dt} ms`;
      this.rebuildGeometryOnly();
    } catch (err) {
      this.toast(err.message, true);
    }
  }

  rebuildGeometryOnly() {
    if (!this.lastRaw) return;
    const rt = this.runtime;
    const p = this.activePreset;
    if (this.lastRaw.mode === 'terrain') {
      const { atlas, opt2d, flip2d } = this.lastRaw;
      this.lastScene = buildTerrainScene(atlas, rt.zOutput, opt2d, flip2d, {
        zScale: rt.zScale,
        selectedIdx: this.selectedIdx,
        flipStart: p.flip ? { x: String(rt.flipAtX), y: String(rt.flipAtY) } : null,
      });
      el('subtitleText').textContent = `${atlas.graph_id} · ${atlas.axis_x} × ${atlas.axis_y} → ${rt.zOutput} · ${atlas.regimes.length} exact convex regimes`;
    } else if (this.lastRaw.mode === 'tune2d') {
      const { tune2d } = this.lastRaw;
      this.lastScene = buildTuningPlateauScene(tune2d, rt.metric, {
        zScale: rt.zScale,
        selectedIdx: this.selectedIdx,
      });
      el('subtitleText').textContent = `${tune2d.graph_id} · ${tune2d.cells_count} polygons in ${tune2d.regions_count} constant-class regions · metric=${rt.metric}`;
    } else if (this.lastRaw.mode === 'slices') {
      const { slices, wAxis } = this.lastRaw;
      this.lastScene = buildStackedSlicesScene(slices, wAxis, rt.zOutput, {
        sliceSpread: rt.sliceSpread,
        activeSlice: rt.activeSlice,
      });
      el('subtitleText').textContent = `${rt.graph.id} · ${slices.length} slices along ${wAxis} ∈ [${p.wMin}, ${p.wMax}]`;
    }
    this.engine.setScene(this.lastScene);
    const safeIdx = Math.min(this.selectedIdx, Math.max(0, (this.lastScene.items?.length || 1) - 1));
    this.selectedIdx = safeIdx;
    this.engine.setSelected(safeIdx);
    this.renderInspector(safeIdx);
  }

  renderInspector(idx) {
    const body = el('inspectorBody');
    body.replaceChildren();
    const item = this.lastScene?.items?.[idx];
    if (!item) {
      el('selBadge').textContent = 'EMPTY';
      body.appendChild(make('p', 'preset-desc', 'No polyhedral cells in current view.'));
      return;
    }

    const kv = (k, v) => {
      const row = make('div', 'kv-row');
      row.appendChild(make('span', 'kv-key', k));
      row.appendChild(make('span', 'kv-val', v));
      return row;
    };

    if (item.kind === 'regime' || item.kind === 'slice') {
      el('selBadge').textContent = item.kind === 'slice' ? `SLICE ${item.wAxis}=${item.wVal} · #${item.index}` : `REGIME #${item.index}`;
      const card = make('div', 'ctrl-card');
      card.appendChild(make('div', 'ctrl-title', `${item.zLabel} (${item.status || 'slice'})`));
      card.appendChild(kv('Formula', item.formula));
      card.appendChild(kv('Witness', item.witness));
      if (item.atWitness !== undefined) card.appendChild(kv('At Witness', item.atWitness));
      if (item.slopeX !== undefined) card.appendChild(kv('Slope ∂z/∂x', item.slopeX));
      if (item.slopeY !== undefined) card.appendChild(kv('Slope ∂z/∂y', item.slopeY));
      card.appendChild(kv('Area Share', item.areaFrac));
      if (item.area) card.appendChild(kv('Exact Area', item.area));
      body.appendChild(card);

      if (item.opt2d) {
        const oCard = make('div', 'ctrl-card');
        oCard.appendChild(make('div', 'ctrl-title', '2D Global Optimum Beacon'));
        oCard.appendChild(kv('Optimal At', `(${item.opt2d.optimal_at.x}, ${item.opt2d.optimal_at.y})`));
        oCard.appendChild(kv('Objective', item.opt2d.objective_value));
        body.appendChild(oCard);
      }

      if (item.flip2d) {
        const fCard = make('div', 'ctrl-card');
        fCard.appendChild(make('div', 'ctrl-title', 'Weighted-L1 Counterfactual Arc'));
        fCard.appendChild(kv('Target At', `(${item.flip2d.target_x}, ${item.flip2d.target_y})`));
        fCard.appendChild(kv('Delta (Δx, Δy)', `(${item.flip2d.delta_x}, ${item.flip2d.delta_y})`));
        fCard.appendChild(kv('L1 Distance', item.flip2d.weighted_l1_distance));
        body.appendChild(fCard);
      }

      const bCard = make('div', 'ctrl-card');
      bCard.appendChild(make('div', 'ctrl-title', 'Active Rule Branches & Citations'));
      const chips = make('div', 'tag-list');
      for (const br of item.branches || []) chips.appendChild(make('span', 'tag-chip', br));
      for (const ct of item.citations || []) chips.appendChild(make('span', 'tag-chip cite', ct));
      if (chips.children.length === 0) chips.appendChild(make('span', 'kv-key', 'none'));
      bCard.appendChild(chips);
      body.appendChild(bCard);
    } else if (item.kind === 'tuneCell') {
      el('selBadge').textContent = item.isBest ? `OPTIMAL · #R${item.region}` : `CELL #${item.index} · #R${item.region}`;
      const card = make('div', 'ctrl-card');
      card.appendChild(make('div', 'ctrl-title', item.inBestReg ? 'Optimal Region Cell' : item.feasible ? 'Feasible Cell' : 'Infeasible Cell'));
      card.appendChild(kv('Witness', item.witness));
      card.appendChild(kv('F1', item.f1));
      card.appendChild(kv('Precision / Recall', `${item.precision} / ${item.recall}`));
      card.appendChild(kv('Accuracy / FPR', `${item.accuracy} / ${item.fpr}`));
      card.appendChild(kv('Weighted Cost', item.cost));
      card.appendChild(kv('Counts', item.counts));
      card.appendChild(kv('Cell Share', item.areaFrac));
      card.appendChild(kv('Optimal Plateau', item.plateauFrac));
      body.appendChild(card);

      const fCard = make('div', 'ctrl-card');
      fCard.appendChild(make('div', 'ctrl-title', 'Region Boundary Record Flips'));
      const list = make('div', 'tag-list');
      for (const bf of item.boundaryFlips || []) list.appendChild(make('span', 'tag-chip flip', bf));
      if (list.children.length === 0) list.appendChild(make('span', 'kv-key', 'No adjacent region flips'));
      fCard.appendChild(list);
      body.appendChild(fCard);
    }
  }

  exportStandalone3D() {
    if (!this.wasm || !this.runtime) return;
    try {
      const p = this.activePreset;
      const rt = this.runtime;
      let res;
      if (p.mode === 'tune2d') {
        res = this.wasm.exportHtml({
          mode: 'tune2d_3d',
          graph: rt.graph,
          axis_x: rt.axisX,
          axis_y: rt.axisY,
          output: p.output,
          positive: p.positive,
          objective: 'f1',
          jsonl: rt.jsonl,
        });
      } else {
        const req = {
          mode: 'atlas2d_3d',
          graph: rt.graph,
          axis_x: rt.axisX,
          axis_y: rt.axisY,
          circumstances: rt.circumstances,
          params: rt.params,
          outputs: p.zOutputs || [rt.zOutput],
          z_output: rt.zOutput,
        };
        if (p.opt) {
          req.objective = p.opt.objective;
          req.direction = p.opt.direction;
        }
        if (p.flip) {
          req.flip_at_x = String(rt.flipAtX);
          req.flip_at_y = String(rt.flipAtY);
          req.weight_x = p.flip.weightX;
          req.weight_y = p.flip.weightY;
          req.step = p.flip.step;
          req.targets = p.flip.targets;
        }
        res = this.wasm.exportHtml(req);
      }
      const blob = new Blob([res.html], { type: 'text/html;charset=utf-8' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `${rt.graph.id || 'graphula'}-3d.html`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
      this.toast(`Exported standalone zero-CDN ${a.download}`);
    } catch (err) {
      this.toast(err.message, true);
    }
  }
}

new StudioApp().init();
