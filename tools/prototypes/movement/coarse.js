'use strict';
// P-1 (plan 2026-12-20-cleanroom-movement §6, D-4, D-5): the coarse route level in front of the cost-to-go fields.
// `P.coarse` picks it: 'full' = the original whole-map field per destination spot (sim.js, untouched, no budget);
// 'fullGroup' = whole-map field per group goal from the budget (control); 'mesh' = arm (a), a Delaunay channel over
// the belief grid's obstacle outlines; 'tile' = arm (b), a 16×16-cell tile portal graph. Every non-'full' field
// covers only its corridor, is cached by (belief version, goal cell, radius class) and is built from a per-tick budget
// counted in cells expanded (`P.budget`, 0 = unlimited); a field that is not ready returns null and the caller steers
// straight. All coarse work runs in `tick()`, before any unit thinks, so a unit reads only what earlier ticks built.
(function (root) {
  const INF = 0x3fffffff, M = 1 << 20, TOL = 0.05;
  class Heap { // binary min-heap of numbers (key * M + payload, or plain float keys with a parallel payload)
    constructor() { this.k = []; this.v = []; }
    get size() { return this.k.length; }
    push(key, val) { const k = this.k, v = this.v; let i = k.length; k.push(key); v.push(val); while (i > 0) { const p = (i - 1) >> 1; if (k[p] <= key) break; k[i] = k[p]; v[i] = v[p]; i = p; } k[i] = key; v[i] = val; }
    pop() { const k = this.k, v = this.v, top = v[0], tk = k[0], lk = k.pop(), lv = v.pop(), m = k.length;
      if (m) { let i = 0; for (;;) { let c = 2 * i + 1; if (c >= m) break; if (c + 1 < m && k[c + 1] < k[c]) c++; if (k[c] >= lk) break; k[i] = k[c]; v[i] = v[c]; i = c; } k[i] = lk; v[i] = lv; }
      this.lastKey = tk; return top; }
  }
  const costFns = (g, r, P) => ({
    mult: (c) => { const k = Math.min(1, Math.max(0, 1 - (g.wd[c] - r) / P.wallD)); return 8 + Math.round(8 * P.wallK * k); },
    ok: (c) => g.wd[c] >= r - TOL,
  });

  // ---------------------------------------------------------------- resumable field restricted to a region
  class RField {
    constructor(g, goal, r, P, region) {
      this.g = g; this.n = g.w * g.h; this.region = region; this.fn = costFns(g, r, P);
      this.dist = new Int32Array(this.n).fill(INF); this.closed = new Uint8Array(this.n); this.h = new Heap();
      this.dist[goal] = 0; this.h.push(goal, goal); // keys are dist * M + cell: equal costs settle in cell order (as sim.js buildField) this.cells = 0; this.ready = false;
    }
    allowed(c) { return this.fn.ok(c) && (!this.region || this.region[c] === 1); }
    run(budget) { // expands at most `budget` cells (0 = all); returns the number expanded
      const g = this.g, w = g.w, n = this.n, dist = this.dist, h = this.h, mult = this.fn.mult; let used = 0;
      while (h.size && (budget <= 0 || used < budget)) {
        const c = h.pop(), dc = Math.floor(h.lastKey / M); if (dc > dist[c]) continue;
        used++; this.closed[c] = 1; const x = c % w, m = mult(c);
        for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
          if (!dx && !dy) continue; const nx = x + dx; if (nx < 0 || nx >= w) continue;
          const nc = c + dy * w + dx; if (nc < 0 || nc >= n || !this.allowed(nc)) continue;
          if (dx && dy && (!this.allowed(c + dx) || !this.allowed(c + dy * w))) continue;
          const nd = dc + (((dx && dy ? 14 : 10) * (m + mult(nc))) >> 4);
          if (nd < dist[nc]) { dist[nc] = nd; h.push(nd * M + nc, nc); }
        }
      }
      this.cells += used; this.ready = h.size === 0; return used;
    }
    extend(added) { // cells just added to the region: re-expand the settled cells that border them
      const w = this.g.w, n = this.n, seen = new Set();
      for (const a of added) { const x = a % w; for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { const nx = x + dx; if (nx < 0 || nx >= w) continue; const c = a + dy * w + dx; if (c < 0 || c >= n || !this.closed[c] || seen.has(c)) continue; seen.add(c); this.h.push(this.dist[c] * M + c, c); } }
      if (this.h.size) this.ready = false;
    }
  }

  // ---------------------------------------------------------------- Dijkstra inside one tile (local arrays)
  function tileDijkstra(g, fn, x0, y0, T, src) {
    const w = g.w, tw = Math.min(T, g.w - x0), th = Math.min(T, g.h - y0), d = new Int32Array(tw * th).fill(INF), h = new Heap();
    const loc = (c) => ((c / w | 0) - y0) * tw + (c % w - x0); let cells = 0;
    d[loc(src)] = 0; h.push(src, src);
    while (h.size) { const c = h.pop(), dc = Math.floor(h.lastKey / M); if (dc > d[loc(c)]) continue; cells++; const x = c % w, y = c / w | 0, m = fn.mult(c);
      for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { if (!dx && !dy) continue; const nx = x + dx, ny = y + dy; if (nx < x0 || nx >= x0 + tw || ny < y0 || ny >= y0 + th) continue;
        const nc = c + dy * w + dx; if (!fn.ok(nc)) continue; if (dx && dy && (!fn.ok(c + dx) || !fn.ok(c + dy * w))) continue;
        const nd = dc + (((dx && dy ? 14 : 10) * (m + fn.mult(nc))) >> 4); if (nd < d[loc(nc)]) { d[loc(nc)] = nd; h.push(nd * M + nc, nc); } } }
    return { d, loc, cells };
  }
  const octile = (w, a, b) => { const dx = Math.abs(a % w - b % w), dy = Math.abs((a / w | 0) - (b / w | 0)); return 10 * Math.max(dx, dy) + 4 * Math.min(dx, dy); };

  // ---------------------------------------------------------------- arm (b): tile portal graph, one per (belief, radius class)
  class TileGraph {
    constructor(co, B, r) { this.co = co; this.B = B; this.r = r; this.T = co.P.tile; this.cache = []; this.jobs = []; this.rescan(null, true); }
    tileOf(c) { const w = this.g.w, T = this.T; return ((c / w | 0) / T | 0) * this.tw + ((c % w) / T | 0); }
    rescan(dirty, initial) { // portal scan of every tile edge; intra-tile costs reused for clean tiles with unchanged nodes
      const g = this.g = this.B.g, w = g.w, T = this.T, fn = this.fn = costFns(g, this.r, this.co.P); this.tw = Math.ceil(g.w / T); this.th = Math.ceil(g.h / T);
      const nodes = this.nodes = [], tn = this.tileNodes = Array.from({ length: this.tw * this.th }, () => []); let checks = 0;
      const pair = (a, b) => { const ia = nodes.length; nodes.push({ cell: a, tile: this.tileOf(a), pair: ia + 1, edges: null }, { cell: b, tile: this.tileOf(b), pair: ia, edges: null }); tn[nodes[ia].tile].push(ia); tn[nodes[ia + 1].tile].push(ia + 1); };
      for (let ty = 0; ty < this.th; ty++) for (let tx = 0; tx < this.tw; tx++) {
        if (tx + 1 < this.tw) { const x = (tx + 1) * T - 1; let run = -1; const y1 = Math.min(g.h, (ty + 1) * T);
          for (let y = ty * T; y <= y1; y++) { checks++; const open = y < y1 && fn.ok(y * w + x) && fn.ok(y * w + x + 1); if (open && run < 0) run = y; if (!open && run >= 0) { const m = (run + y - 1) >> 1; pair(m * w + x, m * w + x + 1); run = -1; } } }
        if (ty + 1 < this.th) { const y = (ty + 1) * T - 1; let run = -1; const x1 = Math.min(g.w, (tx + 1) * T);
          for (let x = tx * T; x <= x1; x++) { checks++; const open = x < x1 && fn.ok(y * w + x) && fn.ok((y + 1) * w + x); if (open && run < 0) run = x; if (!open && run >= 0) { const m = (run + x - 1) >> 1; pair(y * w + m, (y + 1) * w + m); run = -1; } } }
      }
      this.co.stats.scanChecks += checks; this.jobs = [];
      for (let t = 0; t < tn.length; t++) { const sig = tn[t].map(i => nodes[i].cell).join(','), C = this.cache[t];
        if (C && C.sig === sig && !(dirty && dirty.has(t))) { this.link(t, C.costs); continue; }
        this.cache[t] = { sig, costs: new Array(tn[t].length), left: tn[t].length }; if (!tn[t].length) { this.link(t, []); continue; }
        for (let i = 0; i < tn[t].length; i++) this.jobs.push([t, i]); }
      if (initial) { while (this.jobs.length) this.co.stats.initCells += this.runJob(); }
    }
    runJob() { const [t, i] = this.jobs.shift(), T = this.T, C = this.cache[t], ids = this.tileNodes[t], x0 = (t % this.tw) * T, y0 = (t / this.tw | 0) * T;
      const R = tileDijkstra(this.g, this.fn, x0, y0, T, this.nodes[ids[i]].cell); C.costs[i] = ids.map(j => R.d[R.loc(this.nodes[j].cell)]);
      if (--C.left === 0) this.link(t, C.costs); return R.cells; }
    link(t, costs) { const ids = this.tileNodes[t], fn = this.fn;
      ids.forEach((a, i) => { const A = this.nodes[a], E = []; ids.forEach((b, j) => { if (i !== j && costs[i][j] < INF) E.push(b, costs[i][j]); }); const Pn = this.nodes[A.pair]; E.push(A.pair, (10 * (fn.mult(A.cell) + fn.mult(Pn.cell))) >> 4); A.edges = E; }); }
    get clean() { return this.jobs.length === 0; }
    search(gc, targets) { // -> { tiles: Set, cells (search cells), nodes (abstract pops) }
      const g = this.g, w = g.w, T = this.T, tg = this.tileOf(gc), x0 = (tg % this.tw) * T, y0 = (tg / this.tw | 0) * T, R = tileDijkstra(g, this.fn, x0, y0, T, gc);
      const N = this.nodes.length, dist = new Float64Array(N).fill(Infinity), pred = new Int32Array(N).fill(-1), done = new Uint8Array(N), h = new Heap();
      for (const i of this.tileNodes[tg]) { const d = R.d[R.loc(this.nodes[i].cell)]; if (d < INF) { dist[i] = d; h.push(d, i); } }
      // A9-2 (P.routeRegion, plan Amendment 9): a target is reached only from its own region of its tile (the local labels of
      // CompLabels, same belief and class), and a target in the goal's tile is skipped only when it shares the goal's region.
      const RR = !!this.co.P.routeRegion, loc = RR ? this.B.labels(this.r).loc : null, gReg = RR ? loc[gc] : 0;
      const byTile = new Map(); for (const c of targets) { const t = this.tileOf(c), reg = RR ? loc[c] : 0; if (t === tg && reg === gReg) continue; if (!byTile.has(t)) byTile.set(t, []); byTile.get(t).push({ c, reg, best: Infinity, node: -1 }); }
      const all = [].concat(...byTile.values()); let nodes = 0, stopKey = Infinity, unknown = all.length;
      while (h.size) { const a = h.pop(), da = h.lastKey; if (done[a] || da > dist[a]) continue;
        if (da >= stopKey) { stopKey = all.reduce((m, o) => Math.max(m, o.best), 0); if (da >= stopKey) break; }
        done[a] = 1; nodes++; const A = this.nodes[a], L = byTile.get(A.tile), aReg = RR ? loc[A.cell] : 0;
        if (L) for (const o of L) { if (o.reg !== aReg) continue; const v = da + octile(w, o.c, A.cell); if (v < o.best) { if (o.best === Infinity) unknown--; o.best = v; o.node = a; } }
        if (!unknown && stopKey === Infinity) stopKey = all.reduce((m, o) => Math.max(m, o.best), 0);
        const E = A.edges; if (!E) continue; for (let k = 0; k < E.length; k += 2) { const b = E[k], nd = da + E[k + 1]; if (nd < dist[b]) { dist[b] = nd; pred[b] = a; h.push(nd, b); } } }
      const tiles = new Set([tg]), seen = new Uint8Array(N);
      for (const o of all) { tiles.add(this.tileOf(o.c)); for (let a = o.node; a >= 0 && !seen[a]; a = pred[a]) { seen[a] = 1; tiles.add(this.nodes[a].tile); } }
      return { tiles, cells: R.cells, nodes, unreached: all.filter(o => o.node < 0).length };
    }
    cellsOf(t, out) { const g = this.g, T = this.T, x0 = (t % this.tw) * T, y0 = (t / this.tw | 0) * T; for (let y = y0; y < Math.min(g.h, y0 + T); y++) for (let x = x0; x < Math.min(g.w, x0 + T); x++) out.push(y * g.w + x); return out; }
    ring(t) { const tx = t % this.tw, ty = t / this.tw | 0, out = []; for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { const x = tx + dx, y = ty + dy; if ((dx || dy) && x >= 0 && y >= 0 && x < this.tw && y < this.th) out.push(y * this.tw + x); } return out; }
  }

  // ---------------------------------------------------------------- arm (a): Delaunay channel over obstacle outlines
  function delaunay(px, py, X0, Y0, X1, Y1) { // integer points strictly inside [X0,X1]×[Y0,Y1]; exact predicates (|diff| ≤ ~1100)
    const n = px.length, X = Array.from(px).concat([X0, X1, X1, X0]), Y = Array.from(py).concat([Y0, Y0, Y1, Y1]);
    const V = [n, n + 1, n + 2, n, n + 2, n + 3], Nb = [-1, 1, -1, -1, -1, 0], free = [], mark = [0, 0]; let stamp = 0, last = 0;
    const orient = (a, b, c) => (X[b] - X[a]) * (Y[c] - Y[a]) - (Y[b] - Y[a]) * (X[c] - X[a]);
    const inCircle = (t, p) => { const a = V[3 * t], b = V[3 * t + 1], c = V[3 * t + 2], adx = X[a] - X[p], ady = Y[a] - Y[p], bdx = X[b] - X[p], bdy = Y[b] - Y[p], cdx = X[c] - X[p], cdy = Y[c] - Y[p];
      return (adx * adx + ady * ady) * (bdx * cdy - cdx * bdy) + (bdx * bdx + bdy * bdy) * (cdx * ady - adx * cdy) + (cdx * cdx + cdy * cdy) * (adx * bdy - bdx * ady); };
    const cav = [], bnd = [], st = [];
    for (let p = 0; p < n; p++) {
      let t = last, guard = 0;
      walk: for (;;) { if (++guard > 1e6) throw new Error('delaunay: walk did not terminate'); for (let k = 0; k < 3; k++) { const i = (k + guard) % 3, a = V[3 * t + (i + 1) % 3], b = V[3 * t + (i + 2) % 3]; if (orient(a, b, p) < 0) { t = Nb[3 * t + i]; continue walk; } } break; }
      stamp++; cav.length = 0; bnd.length = 0; st.length = 0; st.push(t); mark[t] = stamp;
      while (st.length) { const s = st.pop(); cav.push(s); for (let i = 0; i < 3; i++) { const nb = Nb[3 * s + i];
        if (nb >= 0 && mark[nb] !== stamp && inCircle(nb, p) > 0) { mark[nb] = stamp; st.push(nb); }
        else if (nb < 0 || mark[nb] !== stamp) bnd.push(V[3 * s + (i + 1) % 3], V[3 * s + (i + 2) % 3], nb); } }
      for (const s of cav) free.push(s);
      const startOf = new Map(), endOf = new Map(), made = [];
      for (let k = 0; k < bnd.length; k += 3) { const a = bnd[k], b = bnd[k + 1], nb = bnd[k + 2];
        if (orient(a, b, p) <= 0) throw new Error('delaunay: cavity not star-shaped at point ' + p);
        const t2 = free.length ? free.pop() : (mark.push(0), V.length / 3); V[3 * t2] = a; V[3 * t2 + 1] = b; V[3 * t2 + 2] = p; Nb[3 * t2 + 2] = nb;
        if (nb >= 0) for (let j = 0; j < 3; j++) { const u = V[3 * nb + (j + 1) % 3], v = V[3 * nb + (j + 2) % 3]; if (u === b && v === a) { Nb[3 * nb + j] = t2; break; } }
        startOf.set(a, t2); endOf.set(b, t2); made.push(t2); }
      for (const t2 of made) { const a = V[3 * t2], b = V[3 * t2 + 1]; Nb[3 * t2] = startOf.get(b); Nb[3 * t2 + 1] = endOf.get(a); }
      last = made[0];
    }
    const dead = new Uint8Array(V.length / 3); for (const s of free) dead[s] = 1; // slots freed and not reused
    return { X, Y, V, Nb, dead, nt: V.length / 3 };
  }
  class Mesh { // per belief version; radius-independent (edge clearance stored, compared with r per query)
    constructor(co, B) { const t0 = Date.now(), g = this.g = B.g, w = g.w, h = g.h, blk = (x, y) => x < 0 || y < 0 || x >= w || y >= h || g.b[y * w + x] === 1;
      const pts = []; // outline lattice points: corners of blocked/free boundaries; straight runs keep every second point
      for (let y = 0; y <= h; y++) for (let x = 0; x <= w; x++) { const a = blk(x - 1, y - 1), b = blk(x, y - 1), c = blk(x - 1, y), d = blk(x, y); const s = a + b + c + d; if (s === 0 || s === 4) continue;
        const straight = s === 2 && ((a === b) || (a === c)); if (!straight || ((x + y) & 1) === 0) pts.push([x, y]); }
      const B16 = 16; pts.sort((p, q) => ((p[1] / B16 | 0) - (q[1] / B16 | 0)) || (((p[1] / B16 | 0) & 1 ? -1 : 1) * (p[0] - q[0])) || (p[1] - q[1]));
      const D = this.D = delaunay(pts.map(p => p[0]), pts.map(p => p[1]), -1, -1, w + 1, h + 1); co.stats.meshPts += pts.length; co.stats.meshBuilds++;
      const { X, Y, V, nt } = D, triMap = this.triMap = new Int32Array(w * h).fill(-1), freeCells = new Int32Array(nt);
      for (let t = 0; t < nt; t++) { if (D.dead[t]) continue; const a = V[3 * t], b = V[3 * t + 1], c = V[3 * t + 2];
        const x0 = Math.max(0, Math.floor(Math.min(X[a], X[b], X[c]))), x1 = Math.min(w - 1, Math.ceil(Math.max(X[a], X[b], X[c]))), y0 = Math.max(0, Math.floor(Math.min(Y[a], Y[b], Y[c]))), y1 = Math.min(h - 1, Math.ceil(Math.max(Y[a], Y[b], Y[c])));
        const o = (i, j, qx, qy) => (2 * X[j] - 2 * X[i]) * (qy - 2 * Y[i]) - (2 * Y[j] - 2 * Y[i]) * (qx - 2 * X[i]);
        for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) { const c2 = y * w + x; if (triMap[c2] >= 0) continue; const qx = 2 * x + 1, qy = 2 * y + 1; if (o(a, b, qx, qy) >= 0 && o(b, c, qx, qy) >= 0 && o(c, a, qx, qy) >= 0) { triMap[c2] = t; if (g.wd[c2] >= 0) freeCells[t]++; } } }
      const start = this.start = new Int32Array(nt + 1); for (let c = 0; c < w * h; c++) if (triMap[c] >= 0) start[triMap[c] + 1]++; for (let t = 0; t < nt; t++) start[t + 1] += start[t];
      const fill = start.slice(0, nt), cells = this.cells = new Int32Array(start[nt]); for (let c = 0; c < w * h; c++) if (triMap[c] >= 0) cells[fill[triMap[c]]++] = c;
      this.free = new Uint8Array(nt); this.clr = new Float32Array(3 * nt); this.mixed = 0;
      for (let t = 0; t < nt; t++) { if (D.dead[t]) continue; const a = V[3 * t], b = V[3 * t + 1], c = V[3 * t + 2], cx = (X[a] + X[b] + X[c]) / 3, cy = (Y[a] + Y[b] + Y[c]) / 3;
        this.free[t] = freeCells[t] > 0 || (start[t + 1] === start[t] && !blk(Math.floor(cx), Math.floor(cy))) ? 1 : 0; if (freeCells[t] > 0 && freeCells[t] < start[t + 1] - start[t]) this.mixed++;
        for (let i = 0; i < 3; i++) { const p = V[3 * t + (i + 1) % 3], q = V[3 * t + (i + 2) % 3], len = Math.hypot(X[q] - X[p], Y[q] - Y[p]), k = Math.max(1, Math.ceil(len * 2)); let best = -1e9;
          for (let s = 0; s <= k; s++) { const x = X[p] + (X[q] - X[p]) * s / k, y = Y[p] + (Y[q] - Y[p]) * s / k, ix = Math.min(w - 1, Math.max(0, Math.floor(x))), iy = Math.min(h - 1, Math.max(0, Math.floor(y))); const v = g.wd[iy * w + ix]; if (v > best) best = v; }
          this.clr[3 * t + i] = best; } }
      this.nt = nt; this.ntAlive = nt - D.dead.reduce((a, b) => a + b, 0); co.stats.meshMs += Date.now() - t0;
    }
    triOf(c) { return this.triMap[c]; }
    search(gc, targets, r) { const D = this.D, { X, Y, V, Nb } = D, w = this.g.w, nt = this.nt, tg = this.triMap[gc];
      const dist = new Float64Array(nt).fill(Infinity), pred = new Int32Array(nt).fill(-1), ex = new Float64Array(nt), ey = new Float64Array(nt), done = new Uint8Array(nt), h = new Heap();
      dist[tg] = 0; ex[tg] = gc % w + 0.5; ey[tg] = (gc / w | 0) + 0.5; h.push(0, tg);
      const want = new Set(); for (const c of targets) { const t = this.triMap[c]; if (t >= 0 && t !== tg) want.add(t); } let left = want.size, nodes = 0;
      while (h.size && left > 0) { const t = h.pop(), dt = h.lastKey; if (done[t] || dt > dist[t]) continue; done[t] = 1; nodes++; if (want.has(t)) left--;
        for (let i = 0; i < 3; i++) { const nb = Nb[3 * t + i]; if (nb < 0 || !this.free[nb] || this.clr[3 * t + i] < r - TOL) continue; const p = V[3 * t + (i + 1) % 3], q = V[3 * t + (i + 2) % 3], mx = (X[p] + X[q]) / 2, my = (Y[p] + Y[q]) / 2, nd = dt + Math.hypot(mx - ex[t], my - ey[t]);
          if (nd < dist[nb]) { dist[nb] = nd; pred[nb] = t; ex[nb] = mx; ey[nb] = my; h.push(nd, nb); } } }
      const tris = new Set([tg]); for (const t of want) for (let s = t; s >= 0 && !tris.has(s); s = pred[s]) tris.add(s);
      return { tiles: tris, cells: 0, nodes, unreached: [...want].filter(t => !done[t]).length };
    }
    cellsOf(t, out) { for (let k = this.start[t]; k < this.start[t + 1]; k++) out.push(this.cells[k]); return out; }
    ring(t) { const out = []; for (let i = 0; i < 3; i++) { const nb = this.D.Nb[3 * t + i]; if (nb >= 0) out.push(nb); } return out; }
  }

  // ---------------------------------------------------------------- the coarse level

  // ---------------------------------------------------------------- P-1c: component labels from the tile graph (plan Amendment 6 (d))
  // One per (belief, radius class). Each tile is labelled by a 4-neighbour flood restricted to the tile; every maximal run
  // of cell pairs passable on both sides of a tile edge is one portal (TileGraph's definition) joining one local region on
  // each side; a union-find over all tile regions gives the components. Tiles keep their border labels, so an edge's
  // portals are rebuilt from the two tiles' stored borders without reading a clean tile's cells. On a belief change only
  // the dirty tiles are relabelled; the region numbering, the union over every portal and the roots are redone.
  const compStats = { builds: 0, buildVisits: 0, buildCells: 0, changes: [], checks: 0, mismatches: 0, mismatchAt: [] };
  class CompLabels {
    constructor(B, r, T) {
      const g = B.g; this.B = B; this.r = r; this.T = T; this.w = g.w; this.h = g.h; this.tw = Math.ceil(g.w / T); this.th = Math.ceil(g.h / T);
      const nt = this.tw * this.th; this.loc = new Int32Array(g.w * g.h); this.gen = new Int32Array(g.w * g.h); this.pass = 0;
      this.cnt = new Int32Array(nt); this.bd = new Array(4 * nt); this.ep = new Array(2 * nt); this.base = new Int32Array(nt); this.root = null; this.portals = 0;
      let visits = 0; for (let t = 0; t < nt; t++) visits += this.labelTile(t);
      for (let t = 0; t < nt; t++) { this.edge(t, 0); this.edge(t, 1); }
      const U = this.union(); compStats.builds++; compStats.buildVisits += visits; compStats.buildCells += g.w * g.h;
      this.lastBuild = { r, visits, cells: g.w * g.h, tiles: nt, regions: U.regions, portals: U.portals };
      this.at = this.at.bind(this);
    }
    ok(c) { return this.B.g.wd[c] >= this.r - TOL; }
    tileBox(t) { const T = this.T, x0 = (t % this.tw) * T, y0 = (t / this.tw | 0) * T; return [x0, y0, Math.min(T, this.w - x0), Math.min(T, this.h - y0)]; }
    labelTile(t) { // -> cell visits (the outer scan; the flood pops only cells the scan also visits)
      const w = this.w, [x0, y0, tw, th] = this.tileBox(t), loc = this.loc, gen = this.gen, pass = ++this.pass, st = []; let k = 0, visits = 0;
      for (let y = y0; y < y0 + th; y++) for (let x = x0; x < x0 + tw; x++) { const s = y * w + x; visits++;
        if (gen[s] === pass) continue; gen[s] = pass; if (!this.ok(s)) { loc[s] = 0; continue; }
        loc[s] = ++k; st.push(s);
        while (st.length) { const c = st.pop(), cx = c % w, cy = c / w | 0;
          if (cx > x0) this.flood(c - 1, k, pass, st); if (cx < x0 + tw - 1) this.flood(c + 1, k, pass, st);
          if (cy > y0) this.flood(c - w, k, pass, st); if (cy < y0 + th - 1) this.flood(c + w, k, pass, st); } }
      this.cnt[t] = k; const col = (x) => { const a = new Int32Array(th); for (let i = 0; i < th; i++) a[i] = loc[(y0 + i) * w + x]; return a; }, row = (y) => { const a = new Int32Array(tw); for (let i = 0; i < tw; i++) a[i] = loc[y * w + x0 + i]; return a; };
      this.bd[4 * t] = col(x0); this.bd[4 * t + 1] = col(x0 + tw - 1); this.bd[4 * t + 2] = row(y0); this.bd[4 * t + 3] = row(y0 + th - 1); // left, right, top, bottom
      return visits;
    }
    flood(c, k, pass, st) { if (this.gen[c] === pass) return; if (!this.ok(c)) return; this.gen[c] = pass; this.loc[c] = k; st.push(c); } // impassable cells are left to the outer scan
    edge(t, side) { // side 0: right edge (t | t+1), side 1: bottom edge (t | t+tw); portals as [local label here, local label there, ...]
      const tx = t % this.tw, ty = t / this.tw | 0, out = [];
      if (side === 0 ? tx + 1 < this.tw : ty + 1 < this.th) { const A = this.bd[4 * t + (side ? 3 : 1)], Bn = this.bd[4 * (t + (side ? this.tw : 1)) + (side ? 2 : 0)]; let run = -1;
        for (let i = 0; i <= A.length; i++) { const open = i < A.length && A[i] > 0 && Bn[i] > 0; if (open && run < 0) run = i; if (!open && run >= 0) { out.push(A[run], Bn[run]); run = -1; } } }
      this.ep[2 * t + side] = out;
    }
    union() { // region numbering (one pass over tiles), union over every portal (one pass), roots (one pass over regions)
      const nt = this.tw * this.th, base = this.base; let R = 0; for (let t = 0; t < nt; t++) { base[t] = R; R += this.cnt[t]; }
      const par = new Int32Array(R); for (let i = 0; i < R; i++) par[i] = i;
      const find = (i) => { while (par[i] !== i) { par[i] = par[par[i]]; i = par[i]; } return i; };
      let portals = 0;
      for (let t = 0; t < nt; t++) for (let side = 0; side < 2; side++) { const E = this.ep[2 * t + side], nb = t + (side ? this.tw : 1);
        for (let k = 0; k < E.length; k += 2) { portals++; const a = find(base[t] + E[k] - 1), b = find(base[nb] + E[k + 1] - 1); if (a !== b) { if (a < b) par[b] = a; else par[a] = b; } } }
      const root = new Int32Array(R); for (let i = 0; i < R; i++) root[i] = find(i);
      this.root = root; this.portals = portals; return { regions: R, portals };
    }
    at(c) { const l = this.loc[c]; if (!l) return 0; const T = this.T; return this.root[this.base[((c / this.w | 0) / T | 0) * this.tw + ((c % this.w) / T | 0)] + l - 1] + 1; }
    rebuild(oldG) { // belief changed: relabel the dirty tiles, rebuild their edges from stored borders, redo the union
      const g = this.B.g, w = this.w, T = this.T, pad = Math.ceil((this.r + 0.5) / 0.25), dirty = new Set();
      for (let c = 0; c < w * this.h; c++) if (oldG.b[c] !== g.b[c]) { const x = c % w, y = c / w | 0;
        for (let ty = Math.max(0, (y - pad) / T | 0); ty <= Math.min(this.th - 1, (y + pad) / T | 0); ty++) for (let tx = Math.max(0, (x - pad) / T | 0); tx <= Math.min(this.tw - 1, (x + pad) / T | 0); tx++) dirty.add(ty * this.tw + tx); }
      const D = [...dirty].sort((a, b) => a - b); let visits = 0, dirtyCells = 0;
      for (const t of D) { visits += this.labelTile(t); const b = this.tileBox(t); dirtyCells += b[2] * b[3]; }
      for (const t of D) { const tx = t % this.tw, ty = t / this.tw | 0; this.edge(t, 0); this.edge(t, 1); if (tx > 0) this.edge(t - 1, 0); if (ty > 0) this.edge(t - this.tw, 1); }
      const U = this.union(); let portalCount = 0; for (const E of this.ep) portalCount += E.length / 2;
      const rec = { r: this.r, player: this.B.id, version: this.B.version, visits, dirtyTiles: D.length, dirtyCells, cells: w * this.h, portals: U.portals, portalCount, regions: U.regions, tiles: this.tw * this.th };
      compStats.changes.push(rec); return rec;
    }
  }
  function floodLabels(g, r) { // the whole-map 4-neighbour flood of Belief.comp, uncached (checker only)
    const w = g.w, n = w * g.h, L = new Int32Array(n), st = []; let id = 0;
    for (let s = 0; s < n; s++) { if (L[s] || g.wd[s] < r - TOL) continue; id++; L[s] = id; st.push(s);
      while (st.length) { const c = st.pop(), x = c % w; for (const nc of [c - 1, c + 1, c - w, c + w]) { if (nc < 0 || nc >= n) continue; if (Math.abs(nc % w - x) > 1) continue; if (!L[nc] && g.wd[nc] >= r - TOL) { L[nc] = id; st.push(nc); } } } }
    return { L, count: id };
  }
  function checkPartition(CL, where) { // criterion 1: same passable set, and flood label <-> graph label both functions
    const g = CL.B.g, F = floodLabels(g, CL.r), n = g.w * g.h, f2g = new Int32Array(F.count + 1), g2f = new Map(); let bad = 0;
    for (let c = 0; c < n; c++) { const a = F.L[c], b = CL.at(c); if (!a !== !b) { bad++; break; } if (!a) continue;
      if (f2g[a] === 0) f2g[a] = b; else if (f2g[a] !== b) { bad++; break; }
      const q = g2f.get(b); if (q === undefined) g2f.set(b, a); else if (q !== a) { bad++; break; } }
    compStats.checks++; if (bad) { compStats.mismatches++; if (compStats.mismatchAt.length < 20) compStats.mismatchAt.push(where + ' r=' + CL.r + ' player=' + CL.B.id + ' v=' + CL.B.version); }
    return !bad;
  }
  class Coarse {
    constructor(sim) { this.sim = sim; this.P = sim.P; this.mode = sim.P.coarse; this.q = []; this.graphs = new Map(); this.sync = !!sim.P.sync; // sync: build on request, no budget (diagnostic only)
      this.stats = { tickMax: 0, ticks: 0, fieldCells: 0, searchCells: 0, maint: 0, initCells: 0, scanChecks: 0, nodes: 0, mark: 0, meshPts: 0, meshBuilds: 0, meshMs: 0, ext: 0, extFail: 0, notReady: 0, fields: 0, dropped: 0, unreached: 0, staleUsed: 0 };
      this.perGoal = new Map(); }
    level(B, r) { if (this.mode === 'tile') { const k = B.id + ':' + r; let G = this.graphs.get(k); if (!G || G.B !== B) { G = new TileGraph(this, B, r); this.graphs.set(k, G); } return G; }
      if (this.mode === 'mesh') { if (!B.mesh || B.meshV !== B.version) { B.mesh = new Mesh(this, B); B.meshV = B.version; } return B.mesh; } return null; }
    // Returns the ready field for (belief, goal cell, radius) covering cell uc, or null (caller steers straight).
    field(u, B, gc, r, uc, group) {
      const key = B.version + ':' + r + ':' + gc; let F = B.cf.get(key);
      if (!F) { const targets = [uc]; if (group) for (const o of this.sim.units) if (!o.dead && o !== u && o.player === u.player && o.order.gid === u.order.gid && o.type.r === r) targets.push(B.g.cell(o.x, o.y));
        F = { key, B, gc, r, targets, state: 'search', field: null, region: null, tiles: null, ext: new Map(), extFail: new Set(), pg: this.goalStat(B, r, gc) };
        B.cf.set(key, F); this.q.push(F); this.stats.fields++; if (this.sync) this.tick(); }
      if (F.field && F.field.ready) { if (F.field.dist[uc] < INF) return F.field; this.requestExt(F, uc); if (this.sync) this.tick(); if (F.field.ready && F.field.dist[uc] < INF) return F.field; }
      if (this.P.stale && B.staleCf) { const S = B.staleCf.get(r + ':' + gc); if (S && S.field && S.field.ready && S.field.dist[uc] < INF && S.field.g.w === B.g.w) { this.stats.staleUsed++; return S.field; } }
      this.stats.notReady++; return null;
    }
    goalStat(B, r, gc) { const k = B.id + ':' + r + ':' + gc; let s = this.perGoal.get(k); if (!s) { s = { player: B.id, r, gc, cells: 0, searchCells: 0, versions: 0, ext: 0, tiles0: 0, extTiles: 0, attached: 0, firstTick: this.sim.tick, readyTick: -1 }; this.perGoal.set(k, s); } s.versions++; return s; }
    requestExt(F, uc) { if (this.mode === 'fullGroup' || F.ext.has(uc) || F.extFail.has(uc)) return; F.ext.set(uc, 1); if (!this.q.includes(F)) this.q.push(F); }
    start(F, budgetLeft) { // channel search + region; returns cells used, or -1 when it must wait
      const lv = this.level(F.B, F.r);
      if (this.mode === 'fullGroup') { F.field = new RField(F.B.g, F.gc, F.r, this.P, null); F.state = 'build'; return 0; }
      if (this.mode === 'tile' && (!lv.clean || budgetLeft < this.P.tile * this.P.tile)) return -1;
      const S = lv.search(F.gc, F.targets, F.r); this.stats.nodes += S.nodes; this.stats.unreached += S.unreached;
      const region = new Uint8Array(F.B.g.w * F.B.g.h), add = []; F.tiles = S.tiles; F.region = region; F.pg.tiles0 += S.tiles.size; this.mark(lv, region, S.tiles, add);
      F.field = new RField(F.B.g, F.gc, F.r, this.P, region); F.state = 'build'; F.pg.searchCells += S.cells; return S.cells;
    }
    mark(lv, region, tiles, add) { const tmp = []; for (const t of tiles) { tmp.length = 0; lv.cellsOf(t, tmp); for (const c of tmp) if (!region[c]) { region[c] = 1; add.push(c); } }
      if (this.mode === 'mesh' && this.P.dil > 0) { const g = lv.g, w = g.w, n = w * g.h; let front = add.slice(); for (let k = 0; k < this.P.dil; k++) { const nx = []; for (const c of front) { const x = c % w; for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { const xx = x + dx, cc = c + dy * w + dx; if (xx < 0 || xx >= w || cc < 0 || cc >= n || region[cc]) continue; region[cc] = 1; add.push(cc); nx.push(cc); } } front = nx; } }
      this.stats.mark += add.length; }
    extend(F, budgetLeft) { const lv = this.level(F.B, F.r); if (this.mode === 'tile' && (!lv.clean || budgetLeft < this.P.tile * this.P.tile)) return -1; let used = 0;
      for (const [uc] of [...F.ext]) { if (this.mode === 'tile' && budgetLeft - used < this.P.tile * this.P.tile) break; F.ext.delete(uc); const t = lv.tileOf ? lv.tileOf(uc) : lv.triOf(uc); let tiles;
        const att = t >= 0 && !F.tiles.has(t) && this.P.extAttach > 0 ? this.attach(lv, F, t) : null;
        if (att) { tiles = att; F.pg.attached++; }
        else if (t >= 0 && !F.tiles.has(t)) { const S = lv.search(F.gc, [uc], F.r); this.stats.nodes += S.nodes; used += S.cells; F.pg.searchCells += S.cells; tiles = [...S.tiles].filter(x => !F.tiles.has(x)); }
        else tiles = t >= 0 ? lv.ring(t).filter(x => !F.tiles.has(x)) : [];
        F.extFail.add(uc); // one extension per cell; a cell still outside afterwards steers straight
        if (!tiles.length) { this.stats.extFail++; continue; } for (const x of tiles) F.tiles.add(x); F.pg.extTiles += tiles.length; const add = []; this.mark(lv, F.region, tiles, add); F.field.extend(add); this.stats.ext++; F.pg.ext++; }
      return used; }
    attach(lv, F, t) { // P.extAttach > 0: join the unit's element to the nearest corridor element by a breadth-first walk over
      // element adjacency (tiles: 8 neighbours; triangles: the 3 edge neighbours), at most P.extAttach steps; null = not found
      const prev = new Map([[t, -1]]); let front = [t];
      for (let k = 0; k < this.P.extAttach && front.length; k++) { const nx = [];
        for (const a of front) for (const b of lv.ring(a)) { if (prev.has(b) || (lv.free && !lv.free[b])) continue; prev.set(b, a); this.stats.nodes++;
          if (F.tiles.has(b)) { const out = []; for (let s = a; s >= 0; s = prev.get(s)) out.push(s);
            if (this.P.attachEdge && lv.tw) { // A9-11 (plan Amendment 9): every diagonal step also adds its two orthogonal tiles
              const walk = [b, ...out], tw = lv.tw; for (let i = 0; i + 1 < walk.length; i++) { const p = walk[i], q = walk[i + 1], px = p % tw, py = p / tw | 0, qx = q % tw, qy = q / tw | 0;
                if (px !== qx && py !== qy) for (const o of [py * tw + qx, qy * tw + px]) if (!F.tiles.has(o) && !out.includes(o)) out.push(o); } }
            return out; } nx.push(b); }
        front = nx; }
      return null; }
    tick() { // all coarse work of one tick, in a fixed order: tile maintenance, then fields in request order
      const B = this.P.budget > 0 && !this.sync ? this.P.budget : Infinity; let left = B, used = 0;
      for (const G of this.graphs.values()) while (G.jobs.length && left >= this.P.tile * this.P.tile) { const c = G.runJob(); left -= c; used += c; this.stats.maint += c; }
      for (const F of this.q) { if (F.dead) continue;
        if (F.state === 'search') { const c = this.start(F, left); if (c < 0) continue; left -= c; used += c; this.stats.searchCells += c; }
        if (F.ext.size && F.field && F.field.ready) { const c = this.extend(F, left); if (c > 0) { left -= c; used += c; this.stats.searchCells += c; } }
        if (left <= 0) break; if (F.field.ready) continue;
        const c = F.field.run(left === Infinity ? 0 : left); left -= c; used += c; this.stats.fieldCells += c; F.pg.cells += c; if (F.field.ready && F.pg.readyTick < 0) F.pg.readyTick = this.sim.tick; }
      this.q = this.q.filter(F => !F.dead && (F.state === 'search' || !F.field.ready || F.ext.size));
      this.stats.ticks++; if (used > this.stats.tickMax) this.stats.tickMax = used; this.lastTick = used;
      if (used > B) throw new Error('coarse: tick used ' + used + ' cells, budget ' + B);
    }
    onRebuild(B, oldG) { // belief version changed: drop its fields; mark changed tiles of its graphs dirty
      if (this.P.stale) { const S = new Map(); for (const F of B.cf.values()) if (F.field && F.field.ready) S.set(F.r + ':' + F.gc, F); B.staleCf = S; }
      for (const F of B.cf.values()) { F.dead = true; this.stats.dropped++; } B.cf = new Map();
      if (this.mode !== 'tile' || !oldG) return;
      for (const G of this.graphs.values()) { if (G.B !== B) continue; const g = B.g, w = g.w, T = G.T, pad = Math.ceil((G.r + this.P.wallD + 0.5) / 0.25), dirty = new Set();
        for (let c = 0; c < w * g.h; c++) if (oldG.b[c] !== g.b[c]) { const x = c % w, y = c / w | 0; for (let ty = Math.max(0, (y - pad) / T | 0); ty <= Math.min(G.th - 1, (y + pad) / T | 0); ty++) for (let tx = Math.max(0, (x - pad) / T | 0); tx <= Math.min(G.tw - 1, (x + pad) / T | 0); tx++) dirty.add(ty * G.tw + tx); }
        G.rescan(dirty, false); }
    }
  }
  const api = { Coarse, RField, delaunay, INF, CompLabels, checkPartition, compStats };
  if (typeof module !== 'undefined' && module.exports) module.exports = api; else root.MoveCoarse = api;
})(typeof window !== 'undefined' ? window : globalThis);
