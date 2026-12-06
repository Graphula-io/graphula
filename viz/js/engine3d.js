// Zero-dependency WebGL2 + GLSL ES 3.00 engine with damped OrbitCamera,
// lighting + contour isolines, translucent cliff/slice rendering, and exact ray-triangle picking.

const VERT_SOLID = `#version 300 es
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aNorm;
layout(location=2) in vec3 aCol;
layout(location=3) in float aMeta;
uniform mat4 uMVP;
out vec3 vNorm;
out vec3 vCol;
out vec3 vPos;
out float vMeta;
void main() {
  gl_Position = uMVP * vec4(aPos, 1.0);
  vNorm = aNorm;
  vCol = aCol;
  vPos = aPos;
  vMeta = aMeta;
}`;

const FRAG_SOLID = `#version 300 es
precision highp float;
in vec3 vNorm;
in vec3 vCol;
in vec3 vPos;
in float vMeta;
uniform vec3 uEye;
uniform float uSel;
uniform float uHover;
uniform float uShowContour;
uniform float uAlpha;
out vec4 fragColor;
void main() {
  vec3 n = normalize(vNorm);
  vec3 key = normalize(vec3(0.55, 0.92, 0.42));
  vec3 fill = normalize(vec3(-0.65, 0.35, -0.55));
  vec3 viewDir = normalize(uEye - vPos);
  float diff = max(dot(n, key), 0.0) * 0.56 + max(dot(n, fill), 0.0) * 0.16;
  float hemi = 0.40 + 0.24 * n.y;
  float fres = pow(1.0 - max(dot(n, viewDir), 0.0), 3.0) * 0.24;
  vec3 col = vCol * (hemi + diff) + vec3(0.28, 0.72, 0.98) * fres;
  if (uShowContour > 0.5) {
    float freq = 14.0;
    float g = abs(fract(vPos.y * freq) - 0.5) / max(fwidth(vPos.y * freq), 0.001);
    float line = 1.0 - min(g, 1.0);
    col = mix(col, vec3(0.95, 0.98, 1.0), line * 0.24);
  }
  if (vMeta >= 0.0 && abs(vMeta - uSel) < 0.25) {
    col = mix(col, vec3(1.0, 0.88, 0.32), 0.30);
  } else if (vMeta >= 0.0 && abs(vMeta - uHover) < 0.25) {
    col = mix(col, vec3(0.45, 0.92, 1.0), 0.22);
  }
  fragColor = vec4(col, uAlpha);
}`;

const VERT_LINE = `#version 300 es
layout(location=0) in vec3 aPos;
layout(location=1) in vec3 aCol;
uniform mat4 uMVP;
uniform float uPointSize;
out vec3 vCol;
void main() {
  gl_Position = uMVP * vec4(aPos, 1.0);
  gl_PointSize = uPointSize;
  vCol = aCol;
}`;

const FRAG_LINE = `#version 300 es
precision highp float;
in vec3 vCol;
uniform float uAlpha;
out vec4 fragColor;
void main() {
  fragColor = vec4(vCol, uAlpha);
}`;

function mat4Persp(fov, aspect, near, far) {
  const f = 1 / Math.tan(fov / 2);
  const nf = 1 / (near - far);
  return new Float32Array([
    f / aspect, 0, 0, 0,
    0, f, 0, 0,
    0, 0, (far + near) * nf, -1,
    0, 0, 2 * far * near * nf, 0,
  ]);
}

function mat4LookAt(eye, tgt, up) {
  let zx = eye[0] - tgt[0], zy = eye[1] - tgt[1], zz = eye[2] - tgt[2];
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

function mat4Mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      o[c * 4 + r] =
        a[r] * b[c * 4] +
        a[4 + r] * b[c * 4 + 1] +
        a[8 + r] * b[c * 4 + 2] +
        a[12 + r] * b[c * 4 + 3];
    }
  }
  return o;
}

function mat4Inv(m) {
  const inv = new Float32Array(16);
  inv[0] = m[5]*m[10]*m[15]-m[5]*m[11]*m[14]-m[9]*m[6]*m[15]+m[9]*m[7]*m[14]+m[13]*m[6]*m[11]-m[13]*m[7]*m[10];
  inv[4] = -m[4]*m[10]*m[15]+m[4]*m[11]*m[14]+m[8]*m[6]*m[15]-m[8]*m[7]*m[14]-m[12]*m[6]*m[11]+m[12]*m[7]*m[10];
  inv[8] = m[4]*m[9]*m[15]-m[4]*m[11]*m[13]-m[8]*m[5]*m[15]+m[8]*m[7]*m[13]+m[12]*m[5]*m[11]-m[12]*m[7]*m[9];
  inv[12] = -m[4]*m[9]*m[14]+m[4]*m[10]*m[13]+m[8]*m[5]*m[14]-m[8]*m[6]*m[13]-m[12]*m[5]*m[10]+m[12]*m[6]*m[9];
  inv[1] = -m[1]*m[10]*m[15]+m[1]*m[11]*m[14]+m[9]*m[2]*m[15]-m[9]*m[3]*m[14]-m[13]*m[2]*m[11]+m[13]*m[3]*m[10];
  inv[5] = m[0]*m[10]*m[15]-m[0]*m[11]*m[14]-m[8]*m[2]*m[15]+m[8]*m[3]*m[14]+m[12]*m[2]*m[11]-m[12]*m[3]*m[10];
  inv[9] = -m[0]*m[9]*m[15]+m[0]*m[11]*m[13]+m[8]*m[1]*m[15]-m[8]*m[3]*m[13]-m[12]*m[1]*m[11]+m[12]*m[3]*m[9];
  inv[13] = m[0]*m[9]*m[14]-m[0]*m[10]*m[13]-m[8]*m[1]*m[14]+m[8]*m[2]*m[13]+m[12]*m[1]*m[10]-m[12]*m[2]*m[9];
  inv[2] = m[1]*m[6]*m[15]-m[1]*m[7]*m[14]-m[5]*m[2]*m[15]+m[5]*m[3]*m[14]+m[13]*m[2]*m[7]-m[13]*m[3]*m[6];
  inv[6] = -m[0]*m[6]*m[15]+m[0]*m[7]*m[14]+m[4]*m[2]*m[15]-m[4]*m[3]*m[14]-m[12]*m[2]*m[7]+m[12]*m[3]*m[6];
  inv[10] = m[0]*m[5]*m[15]-m[0]*m[7]*m[13]-m[4]*m[1]*m[15]+m[4]*m[3]*m[13]+m[12]*m[1]*m[7]-m[12]*m[3]*m[5];
  inv[14] = -m[0]*m[5]*m[14]+m[0]*m[6]*m[13]+m[4]*m[1]*m[14]-m[4]*m[2]*m[13]-m[12]*m[1]*m[6]+m[12]*m[2]*m[5];
  inv[3] = -m[1]*m[6]*m[11]+m[1]*m[7]*m[10]+m[5]*m[2]*m[11]-m[5]*m[3]*m[10]-m[9]*m[2]*m[7]+m[9]*m[3]*m[6];
  inv[7] = m[0]*m[6]*m[11]-m[0]*m[7]*m[10]-m[4]*m[2]*m[11]+m[4]*m[3]*m[10]+m[8]*m[2]*m[7]-m[8]*m[3]*m[6];
  inv[11] = -m[0]*m[5]*m[11]+m[0]*m[7]*m[9]+m[4]*m[1]*m[11]-m[4]*m[3]*m[9]-m[8]*m[1]*m[7]+m[8]*m[3]*m[5];
  inv[15] = m[0]*m[5]*m[10]-m[0]*m[6]*m[9]-m[4]*m[1]*m[10]+m[4]*m[2]*m[9]+m[8]*m[1]*m[6]-m[8]*m[2]*m[5];
  const det = m[0]*inv[0]+m[1]*inv[4]+m[2]*inv[8]+m[3]*inv[12];
  if (Math.abs(det) < 1e-12) return null;
  for (let i = 0; i < 16; i++) inv[i] /= det;
  return inv;
}

function unproject(ndcX, ndcY, ndcZ, invVP) {
  const x = invVP[0]*ndcX + invVP[4]*ndcY + invVP[8]*ndcZ + invVP[12];
  const y = invVP[1]*ndcX + invVP[5]*ndcY + invVP[9]*ndcZ + invVP[13];
  const z = invVP[2]*ndcX + invVP[6]*ndcY + invVP[10]*ndcZ + invVP[14];
  const w = invVP[3]*ndcX + invVP[7]*ndcY + invVP[11]*ndcZ + invVP[15];
  return [x / w, y / w, z / w];
}

export class Engine3D {
  constructor(canvas, labelsLayer, onSelect) {
    this.canvas = canvas;
    this.labelsLayer = labelsLayer;
    this.onSelect = onSelect;
    this.gl = canvas.getContext('webgl2', { antialias: true, alpha: true });

    this.cam = { yaw: -0.74, pitch: 0.58, dist: 2.38, target: [0, 0.2, 0] };
    this.goal = { yaw: -0.74, pitch: 0.58, dist: 2.38, target: [0, 0.2, 0] };
    this.options = { showWire: true, showContour: true, showFootprint: true, spin: false };
    this.selectedIdx = 0;
    this.hoverIdx = -1;
    this.scene = null;
    this.buffers = null;
    this.labelNodes = [];

    if (this.gl) {
      this._initPrograms();
    }
    this._bindEvents();
    requestAnimationFrame(() => this._frame());
  }

  _compile(type, src) {
    const gl = this.gl;
    const sh = gl.createShader(type);
    gl.shaderSource(sh, src);
    gl.compileShader(sh);
    if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
      throw new Error(gl.getShaderInfoLog(sh) || 'shader compile error');
    }
    return sh;
  }

  _link(vs, fs) {
    const gl = this.gl;
    const p = gl.createProgram();
    gl.attachShader(p, this._compile(gl.VERTEX_SHADER, vs));
    gl.attachShader(p, this._compile(gl.FRAGMENT_SHADER, fs));
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
      throw new Error(gl.getProgramInfoLog(p) || 'program link error');
    }
    return p;
  }

  _initPrograms() {
    this.solidProg = this._link(VERT_SOLID, FRAG_SOLID);
    this.lineProg = this._link(VERT_LINE, FRAG_LINE);
  }

  setScene(scene) {
    this.scene = scene;
    if (!this.gl || !scene) return;
    const gl = this.gl;
    if (this.buffers) {
      for (const b of Object.values(this.buffers)) gl.deleteBuffer(b);
    }
    const mk = (arr) => {
      const b = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, b);
      gl.bufferData(gl.ARRAY_BUFFER, arr, gl.STATIC_DRAW);
      return b;
    };
    this.buffers = {
      triPos: mk(scene.triPos),
      triNorm: mk(scene.triNorm),
      triCol: mk(scene.triCol),
      triMeta: mk(scene.triMeta),
      alphaPos: mk(scene.alphaPos),
      alphaNorm: mk(scene.alphaNorm),
      alphaCol: mk(scene.alphaCol),
      alphaMeta: mk(scene.alphaMeta),
      wallPos: mk(scene.wallPos),
      wallCol: mk(scene.wallCol),
      wirePos: mk(scene.wirePos),
      wireCol: mk(scene.wireCol),
      gridPos: mk(scene.gridPos),
      gridCol: mk(scene.gridCol),
      markerPos: mk(scene.markerPos),
      markerCol: mk(scene.markerCol),
    };
    this._syncLabelPool((scene.labels || []).length);
  }

  _syncLabelPool(count) {
    while (this.labelNodes.length < count) {
      const el = document.createElement('div');
      el.className = 'axis-lbl';
      this.labelsLayer.appendChild(el);
      this.labelNodes.push(el);
    }
    while (this.labelNodes.length > count) {
      const el = this.labelNodes.pop();
      el.remove();
    }
  }

  setSelected(idx) {
    this.selectedIdx = idx;
  }

  setOptions(patch) {
    Object.assign(this.options, patch);
  }

  setCameraPreset(kind) {
    if (kind === 'iso') {
      this.goal = { yaw: -0.74, pitch: 0.58, dist: 2.38, target: [0, 0.2, 0] };
    } else if (kind === 'top') {
      this.goal = { yaw: -1.57, pitch: 1.50, dist: 2.30, target: [0, 0.1, 0] };
    } else if (kind === 'cliff') {
      this.goal = { yaw: -0.14, pitch: 0.22, dist: 2.24, target: [0, 0.24, 0] };
    }
  }

  _eye() {
    const cp = Math.cos(this.cam.pitch);
    return [
      this.cam.target[0] + this.cam.dist * cp * Math.cos(this.cam.yaw),
      this.cam.target[1] + this.cam.dist * Math.sin(this.cam.pitch),
      this.cam.target[2] + this.cam.dist * cp * Math.sin(this.cam.yaw),
    ];
  }

  _mvp() {
    const aspect = Math.max(1, this.canvas.width) / Math.max(1, this.canvas.height);
    const proj = mat4Persp(0.68, aspect, 0.04, 45.0);
    const view = mat4LookAt(this._eye(), this.cam.target, [0, 1, 0]);
    return mat4Mul(proj, view);
  }

  _pickAt(clientX, clientY) {
    if (!this.scene || !this.scene.pickTris || this.scene.pickTris.length === 0) return -1;
    const rect = this.canvas.getBoundingClientRect();
    const ndcX = ((clientX - rect.left) / rect.width) * 2 - 1;
    const ndcY = 1 - ((clientY - rect.top) / rect.height) * 2;
    const inv = mat4Inv(this._mvp());
    if (!inv) return -1;
    const p0 = unproject(ndcX, ndcY, -1, inv);
    const p1 = unproject(ndcX, ndcY, 1, inv);
    const dx = p1[0] - p0[0], dy = p1[1] - p0[1], dz = p1[2] - p0[2];
    const dl = Math.hypot(dx, dy, dz) || 1;
    const dir = [dx / dl, dy / dl, dz / dl];

    let bestT = Infinity;
    let bestIdx = -1;
    for (const tri of this.scene.pickTris) {
      const e1 = [tri.b[0] - tri.a[0], tri.b[1] - tri.a[1], tri.b[2] - tri.a[2]];
      const e2 = [tri.c[0] - tri.a[0], tri.c[1] - tri.a[1], tri.c[2] - tri.a[2]];
      const h = [dir[1] * e2[2] - dir[2] * e2[1], dir[2] * e2[0] - dir[0] * e2[2], dir[0] * e2[1] - dir[1] * e2[0]];
      const a = e1[0] * h[0] + e1[1] * h[1] + e1[2] * h[2];
      if (Math.abs(a) < 1e-7) continue;
      const f = 1 / a;
      const s = [p0[0] - tri.a[0], p0[1] - tri.a[1], p0[2] - tri.a[2]];
      const u = f * (s[0] * h[0] + s[1] * h[1] + s[2] * h[2]);
      if (u < 0 || u > 1) continue;
      const q = [s[1] * e1[2] - s[2] * e1[1], s[2] * e1[0] - s[0] * e1[2], s[0] * e1[1] - s[1] * e1[0]];
      const v = f * (dir[0] * q[0] + dir[1] * q[1] + dir[2] * q[2]);
      if (v < 0 || u + v > 1) continue;
      const t = f * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
      if (t > 0 && t < bestT) {
        bestT = t;
        bestIdx = tri.idx;
      }
    }
    return bestIdx;
  }

  _bindEvents() {
    let drag = null;
    let moved = false;
    this.canvas.addEventListener('contextmenu', (e) => e.preventDefault());
    this.canvas.addEventListener('pointerdown', (e) => {
      drag = { x: e.clientX, y: e.clientY, pan: e.shiftKey || e.button === 2 };
      moved = false;
      this.canvas.setPointerCapture(e.pointerId);
    });
    this.canvas.addEventListener('pointermove', (e) => {
      if (!drag) {
        this.hoverIdx = this._pickAt(e.clientX, e.clientY);
        return;
      }
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (Math.hypot(dx, dy) > 3) moved = true;
      drag.x = e.clientX;
      drag.y = e.clientY;
      if (drag.pan) {
        const s = this.goal.dist * 0.0014;
        this.goal.target[0] -= Math.sin(this.goal.yaw) * dx * s;
        this.goal.target[2] += Math.cos(this.goal.yaw) * dx * s;
        this.goal.target[1] += dy * s;
      } else {
        this.goal.yaw += dx * 0.007;
        this.goal.pitch = Math.max(0.06, Math.min(1.53, this.goal.pitch + dy * 0.007));
      }
    });
    this.canvas.addEventListener('pointerup', (e) => {
      if (drag && !moved) {
        const hit = this._pickAt(e.clientX, e.clientY);
        if (hit >= 0) {
          this.selectedIdx = hit;
          if (this.onSelect) this.onSelect(hit);
        }
      }
      drag = null;
    });
    this.canvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      this.goal.dist = Math.max(0.85, Math.min(8.0, this.goal.dist * (1 + e.deltaY * 0.001)));
    }, { passive: false });
  }

  _updateLabels(mvp) {
    if (!this.scene || !this.scene.labels) return;
    const w = this.canvas.clientWidth;
    const h = this.canvas.clientHeight;
    for (let i = 0; i < this.scene.labels.length; i++) {
      const item = this.scene.labels[i];
      const el = this.labelNodes[i];
      const p = item.p;
      const cx = mvp[0]*p[0] + mvp[4]*p[1] + mvp[8]*p[2] + mvp[12];
      const cy = mvp[1]*p[0] + mvp[5]*p[1] + mvp[9]*p[2] + mvp[13];
      const cw = mvp[3]*p[0] + mvp[7]*p[1] + mvp[11]*p[2] + mvp[15];
      if (cw > 0.05) {
        const sx = (cx / cw * 0.5 + 0.5) * w;
        const sy = (-cy / cw * 0.5 + 0.5) * h;
        if (sx >= 10 && sx <= w - 10 && sy >= 10 && sy <= h - 10) {
          el.hidden = false;
          el.className = item.title ? 'axis-lbl title' : 'axis-lbl';
          el.textContent = item.text;
          el.style.left = `${sx.toFixed(1)}px`;
          el.style.top = `${sy.toFixed(1)}px`;
          continue;
        }
      }
      el.hidden = true;
    }
  }

  _drawSolid(posBuf, normBuf, colBuf, metaBuf, vertCount, mvp, eye, alpha) {
    if (vertCount === 0) return;
    const gl = this.gl;
    gl.useProgram(this.solidProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(this.solidProg, 'uMVP'), false, mvp);
    gl.uniform3fv(gl.getUniformLocation(this.solidProg, 'uEye'), eye);
    gl.uniform1f(gl.getUniformLocation(this.solidProg, 'uSel'), this.selectedIdx);
    gl.uniform1f(gl.getUniformLocation(this.solidProg, 'uHover'), this.hoverIdx);
    gl.uniform1f(gl.getUniformLocation(this.solidProg, 'uShowContour'), this.options.showContour ? 1.0 : 0.0);
    gl.uniform1f(gl.getUniformLocation(this.solidProg, 'uAlpha'), alpha);

    for (const [loc, buf, sz] of [[0, posBuf, 3], [1, normBuf, 3], [2, colBuf, 3], [3, metaBuf, 1]]) {
      gl.bindBuffer(gl.ARRAY_BUFFER, buf);
      gl.enableVertexAttribArray(loc);
      gl.vertexAttribPointer(loc, sz, gl.FLOAT, false, 0, 0);
    }
    gl.drawArrays(gl.TRIANGLES, 0, vertCount);
    gl.disableVertexAttribArray(3);
  }

  _drawLines(mode, posBuf, colBuf, vertCount, mvp, alpha, pointSize = 1.0) {
    if (vertCount === 0) return;
    const gl = this.gl;
    gl.useProgram(this.lineProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(this.lineProg, 'uMVP'), false, mvp);
    gl.uniform1f(gl.getUniformLocation(this.lineProg, 'uAlpha'), alpha);
    gl.uniform1f(gl.getUniformLocation(this.lineProg, 'uPointSize'), pointSize);
    gl.bindBuffer(gl.ARRAY_BUFFER, posBuf);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
    gl.bindBuffer(gl.ARRAY_BUFFER, colBuf);
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 0, 0);
    gl.drawArrays(mode, 0, vertCount);
  }

  _frame() {
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const w = Math.max(1, Math.floor(this.canvas.clientWidth * dpr));
    const h = Math.max(1, Math.floor(this.canvas.clientHeight * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }

    if (this.options.spin) this.goal.yaw += 0.0045;
    const damp = 0.16;
    this.cam.yaw += (this.goal.yaw - this.cam.yaw) * damp;
    this.cam.pitch += (this.goal.pitch - this.cam.pitch) * damp;
    this.cam.dist += (this.goal.dist - this.cam.dist) * damp;
    for (let i = 0; i < 3; i++) {
      this.cam.target[i] += (this.goal.target[i] - this.cam.target[i]) * damp;
    }

    const mvp = this._mvp();
    const eye = this._eye();
    this._updateLabels(mvp);

    if (this.gl && this.scene && this.buffers) {
      const gl = this.gl;
      gl.viewport(0, 0, w, h);
      gl.clearColor(0.02, 0.031, 0.067, 1.0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);

      // 1. Base footprint grid
      if (this.options.showFootprint) {
        this._drawLines(gl.LINES, this.buffers.gridPos, this.buffers.gridCol, this.scene.gridPos.length / 3, mvp, 0.85);
      }

      // 2. Opaque polyhedral regimes or tuning prisms
      this._drawSolid(
        this.buffers.triPos,
        this.buffers.triNorm,
        this.buffers.triCol,
        this.buffers.triMeta,
        this.scene.triPos.length / 3,
        mvp,
        eye,
        1.0
      );

      // 3. Translucent stacked volume slices & vertical cliff walls
      if (this.scene.alphaPos.length > 0 || this.scene.wallPos.length > 0) {
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
        gl.depthMask(false);
        this._drawSolid(
          this.buffers.alphaPos,
          this.buffers.alphaNorm,
          this.buffers.alphaCol,
          this.buffers.alphaMeta,
          this.scene.alphaPos.length / 3,
          mvp,
          eye,
          0.62
        );
        this._drawLines(gl.TRIANGLES, this.buffers.wallPos, this.buffers.wallCol, this.scene.wallPos.length / 3, mvp, 0.42);
        gl.depthMask(true);
        gl.disable(gl.BLEND);
      }

      // 4. Crisp edges, creases, and counterfactual curves
      if (this.options.showWire) {
        this._drawLines(gl.LINES, this.buffers.wirePos, this.buffers.wireCol, this.scene.wirePos.length / 3, mvp, 0.9);
      }

      // 5. 3D optimum beacons & flip anchors
      this._drawLines(gl.POINTS, this.buffers.markerPos, this.buffers.markerCol, this.scene.markerPos.length / 3, mvp, 1.0, 12.0);
    }

    requestAnimationFrame(() => this._frame());
  }
}
