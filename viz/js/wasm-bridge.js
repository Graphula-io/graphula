// Zero-dependency WebAssembly bridge for Graphula's packed-(u64) linear-memory ABI.

const encoder = new TextEncoder();
const decoder = new TextDecoder();

export function ratToNum(raw) {
  if (typeof raw === 'number') return raw;
  if (typeof raw !== 'string') return 0;
  const s = raw.trim();
  if (!s) return 0;
  const slash = s.indexOf('/');
  if (slash >= 0) {
    const num = Number(s.slice(0, slash));
    const den = Number(s.slice(slash + 1));
    return den === 0 ? 0 : num / den;
  }
  const n = Number(s);
  return Number.isFinite(n) ? n : 0;
}

export function fmtRat(raw, decimals = 2) {
  if (raw === null || raw === undefined) return 'n/a';
  const s = String(raw);
  if (!s.includes('/')) return s;
  const v = ratToNum(s);
  return `${v.toFixed(decimals)} (exact: ${s})`;
}

export class GraphulaWasm {
  constructor(instance) {
    this.exports = instance.exports;
    this.memory = instance.exports.memory;
  }

  static async load(url = 'assets/graphula_ffi.wasm') {
    const resp = await fetch(url);
    if (!resp.ok) {
      throw new Error(`Failed to fetch ${url} (${resp.status}). Run: sh hack/build-viz.sh`);
    }
    const bytes = await resp.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return new GraphulaWasm(instance);
  }

  _call(fnName, payload) {
    const fn = this.exports[fnName];
    if (typeof fn !== 'function') {
      throw new Error(`Missing WASM export: ${fnName}`);
    }
    const json = typeof payload === 'string' ? payload : JSON.stringify(payload);
    const inBytes = encoder.encode(json);
    const inPtr = this.exports.graphula_wasm_alloc(inBytes.length);
    if (!inPtr && inBytes.length > 0) {
      throw new Error('WASM allocation failed');
    }
    try {
      if (inBytes.length > 0) {
        new Uint8Array(this.memory.buffer, inPtr, inBytes.length).set(inBytes);
      }
      const packed = fn(inPtr, inBytes.length);
      const val = typeof packed === 'bigint' ? packed : BigInt(packed);
      const outPtr = Number(val >> 32n);
      const outLen = Number(val & 0xffffffffn);
      let outStr;
      try {
        const view = new Uint8Array(this.memory.buffer, outPtr, outLen);
        outStr = decoder.decode(view);
      } finally {
        this.exports.graphula_wasm_free(outPtr, outLen);
      }
      const parsed = JSON.parse(outStr);
      if (!parsed.ok) {
        throw new Error(parsed.error || `Graphula ${fnName} returned error`);
      }
      return parsed;
    } finally {
      this.exports.graphula_wasm_free(inPtr, inBytes.length);
    }
  }

  validate(graph) { return this._call('graphula_wasm_validate', graph); }
  evalPoint(req) { return this._call('graphula_wasm_eval', req); }
  atlas2d(req) { return this._call('graphula_wasm_atlas2d', req); }
  optimize2d(req) { return this._call('graphula_wasm_optimize2d', req); }
  flip2d(req) { return this._call('graphula_wasm_flip2d', req); }
  tune2d(req) { return this._call('graphula_wasm_tune2d', req); }
  exportHtml(req) { return this._call('graphula_wasm_export_html', req); }
}
