'use strict';
// Prototype of the proposed ground-movement architecture (script, for iteration only).
// Layers: (1) belief grid + cost-to-go fields  (2) order logic / slot rings
//         (3) interval steering with side commitment  (4) contact resolution  (5) terrain clamp.
// Floats are used for speed of iteration, but unit state is snapped to a 1/4096 lattice every
// tick and every decision reads only the previous tick's snapshot in unit-id order.
(function (root) {
  const DT = 1 / 25, Q = 4096, CS = 0.25, INF = 0x3fffffff;
  const P = { // tunables (ablated in run.js)
    retarget: true, gapFill: true, routeOwnsHold: true, mfield: true, mfEvery: 8, mfRounds: 3, mfRanks: 3, mfSpill: true, mfHard: true, look: 3.0,          // steering look-ahead (world units)
    margin: 0.06,       // extra clearance when walking around a unit
    soft: 0.12,         // overlap allowed between two *moving* friends (fraction of radius sum)
    wallK: 1.5,         // wall-proximity cost multiplier in fields
    wallD: 1.0,         // distance over which the wall cost fades
    commitTtl: 12,      // ticks a chosen side stays committed after the block clears
    followGap: 0.6,     // start speed-matching a same-direction friend ahead inside this gap
    slotPad: 0.03,      // angular padding of melee slots (world units of radius)
    nudge: 0.3,         // mobility of an anchored attacker for tangential nudges (0 = rigid)
    bug: true, steering: true, follow: true, slots: true, rightBias: true, // ablation switches
    lead: 1.0,          // melee slot rings are centred on the target's predicted position (0 = off)
    softMax: 1.2,       // largest detour angle (rad) accepted to walk around pushable friends before pushing instead
    creep: 0.3,         // a follower never slows below this fraction of its speed (keeps queues from freezing)
    chain: 28,          // field look-ahead cells
    // P-1 coarse route level (coarse.js): 'full' = whole-map field per destination spot (the reference, unbudgeted);
    // 'fullGroup' | 'mesh' | 'tile' = one field per group goal, corridor-limited (mesh, tile), from a per-tick budget
    coarse: 'full', budget: 8192, tile: 16, dil: 4, stale: false, extAttach: 4, sync: false,
  };
  const Co = typeof module !== 'undefined' ? require('./coarse.js') : root.MoveCoarse;
  const angd = (a, b) => { let d = a - b; while (d > Math.PI) d -= 2 * Math.PI; while (d <= -Math.PI) d += 2 * Math.PI; return d; };
  const q = (v) => Math.round(v * Q) / Q;

  // ---------------------------------------------------------------- grid
  function edt1d(f, n, d, v, z) {
    let k = 0; v[0] = 0; z[0] = -1e20; z[1] = 1e20;
    for (let i = 1; i < n; i++) {
      let s;
      for (;;) { const p = v[k]; s = ((f[i] + i * i) - (f[p] + p * p)) / (2 * i - 2 * p); if (s <= z[k]) k--; else break; }
      k++; v[k] = i; z[k] = s; z[k + 1] = 1e20;
    }
    k = 0;
    for (let i = 0; i < n; i++) { while (z[k + 1] < i) k++; const p = v[k]; d[i] = (i - p) * (i - p) + f[p]; }
  }
  function edt(src, w, h, val) { // squared distance (cells) to nearest cell with src==val
    const out = new Float64Array(w * h), n = Math.max(w, h);
    const f = new Float64Array(n), d = new Float64Array(n), v = new Int32Array(n), z = new Float64Array(n + 1);
    for (let x = 0; x < w; x++) {
      for (let y = 0; y < h; y++) f[y] = src[y * w + x] === val ? 0 : 1e12;
      edt1d(f, h, d, v, z); for (let y = 0; y < h; y++) out[y * w + x] = d[y];
    }
    for (let y = 0; y < h; y++) {
      for (let x = 0; x < w; x++) f[x] = out[y * w + x];
      edt1d(f, w, d, v, z); for (let x = 0; x < w; x++) out[y * w + x] = d[x];
    }
    return out;
  }
  class Grid {
    constructor(W, H) { this.w = Math.round(W / CS); this.h = Math.round(H / CS); this.W = W; this.H = H; this.b = new Uint8Array(this.w * this.h); this.wd = new Float32Array(this.w * this.h); }
    clone() { const g = new Grid(this.W, this.H); g.b.set(this.b); g.wd.set(this.wd); return g; }
    rect(x0, y0, x1, y1, v = 1) {
      for (let y = Math.max(0, Math.round(y0 / CS)); y < Math.min(this.h, Math.round(y1 / CS)); y++)
        for (let x = Math.max(0, Math.round(x0 / CS)); x < Math.min(this.w, Math.round(x1 / CS)); x++) this.b[y * this.w + x] = v;
    }
    circle(cx, cy, r) { for (let y = 0; y < this.h; y++) for (let x = 0; x < this.w; x++) { const dx = (x + .5) * CS - cx, dy = (y + .5) * CS - cy; if (dx * dx + dy * dy < r * r) this.b[y * this.w + x] = 1; } }
    border() { this.rect(0, 0, this.W, CS * 2); this.rect(0, this.H - CS * 2, this.W, this.H); this.rect(0, 0, CS * 2, this.H); this.rect(this.W - CS * 2, 0, this.W, this.H); }
    finalize() {
      const a = edt(this.b, this.w, this.h, 1), i = edt(this.b, this.w, this.h, 0);
      for (let k = 0; k < this.wd.length; k++) this.wd[k] = this.b[k] ? -(Math.sqrt(i[k]) * CS - CS / 2) : Math.sqrt(a[k]) * CS - CS / 2;
    }
    cell(x, y) { const cx = Math.min(this.w - 1, Math.max(0, Math.floor(x / CS))), cy = Math.min(this.h - 1, Math.max(0, Math.floor(y / CS))); return cy * this.w + cx; }
    cx(c) { return (c % this.w + .5) * CS; } cy(c) { return (Math.floor(c / this.w) + .5) * CS; }
    wdAt(x, y) { // bilinear signed wall distance
      let gx = x / CS - .5, gy = y / CS - .5;
      gx = Math.min(this.w - 1.001, Math.max(0, gx)); gy = Math.min(this.h - 1.001, Math.max(0, gy));
      const x0 = Math.floor(gx), y0 = Math.floor(gy), fx = gx - x0, fy = gy - y0, i = y0 * this.w + x0, d = this.wd;
      return (d[i] * (1 - fx) + d[i + 1] * fx) * (1 - fy) + (d[i + this.w] * (1 - fx) + d[i + this.w + 1] * fx) * fy;
    }
    los(x0, y0, x1, y1, r) { // sphere-traced clearance test, bounded steps
      const dx = x1 - x0, dy = y1 - y0, len = Math.hypot(dx, dy); if (len < 1e-6) return true;
      let t = 0;
      for (let n = 0; n < 96; n++) {
        const w = this.wdAt(x0 + dx * t / len, y0 + dy * t / len) - r;
        if (w < -0.03) return false;
        if (t >= len) return true;
        t = Math.min(len, t + Math.max(w, CS * 0.5));
      }
      return false;
    }
  }
  // integer cost-to-go field (Dijkstra, 10/14 steps, wall-proximity cost)
  function buildField(g, goal, r) {
    const w = g.w, n = w * g.h, dist = new Int32Array(n).fill(INF), tol = 0.05;
    const mult = (c) => { const k = Math.min(1, Math.max(0, 1 - (g.wd[c] - r) / P.wallD)); return 8 + Math.round(8 * P.wallK * k); };
    const heap = []; const push = (k) => { let i = heap.length; heap.push(k); while (i > 0) { const p = (i - 1) >> 1; if (heap[p] <= k) break; heap[i] = heap[p]; i = p; } heap[i] = k; };
    const pop = () => { const top = heap[0], k = heap.pop(); const m = heap.length; if (m) { let i = 0; for (;;) { let c = 2 * i + 1; if (c >= m) break; if (c + 1 < m && heap[c + 1] < heap[c]) c++; if (heap[c] >= k) break; heap[i] = heap[c]; i = c; } heap[i] = k; } return top; };
    const M = 1 << 20; if (n > M) throw new Error('grid too large');
    dist[goal] = 0; push(goal);
    const ok = (c) => g.wd[c] >= r - tol;
    while (heap.length) {
      const k = pop(), c = k % M, dc = Math.floor(k / M); if (dc > dist[c]) continue;
      const x = c % w, m = mult(c);
      for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
        if (!dx && !dy) continue; const nx = x + dx; if (nx < 0 || nx >= w) continue;
        const nc = c + dy * w + dx; if (nc < 0 || nc >= n || !ok(nc)) continue;
        if (dx && dy && (!ok(c + dx) || !ok(c + dy * w))) continue;
        const nd = dc + (((dx && dy ? 14 : 10) * (m + mult(nc))) >> 4);
        if (nd < dist[nc]) { dist[nc] = nd; push(nd * M + nc); }
      }
    }
    return dist;
  }
  class Belief { // what one player thinks the terrain is
    constructor(grid, id) { this.g = grid.clone(); this.fields = new Map(); this.comps = new Map(); this.near = new Map(); this.version = 0; this.builds = 0; this.id = id; this.cf = new Map(); }
    rebuild(sim, p) { // static terrain + structures this player has seen + units on Hold Position (they never make way)
      const oldG = this.g; this.g = sim.grid0.clone(); for (const s of sim.structs) if (s.seen[p]) this.g.rect(s.x0, s.y0, s.x1, s.y1, 1);
      for (const o of sim.units) { if (o.dead || !o.hold) continue; const R = o.type.r - 0.04, g = this.g; for (let y = Math.max(0, Math.floor((o.y - R) / CS)); y < Math.min(g.h, Math.ceil((o.y + R) / CS)); y++) for (let x = Math.max(0, Math.floor((o.x - R) / CS)); x < Math.min(g.w, Math.ceil((o.x + R) / CS)); x++) { const dx = (x + .5) * CS - o.x, dy = (y + .5) * CS - o.y; if (dx * dx + dy * dy < R * R) g.b[y * g.w + x] = 1; } }
      this.g.finalize(); this.fields.clear(); this.comps.clear(); this.near.clear(); this.version++; if (sim.coarse) sim.coarse.onRebuild(this, oldG); }
    comp(r) {
      let L = this.comps.get(r); if (L) return L;
      const g = this.g, w = g.w, n = w * g.h; L = new Int32Array(n); let id = 0; const st = [];
      for (let s = 0; s < n; s++) {
        if (L[s] || g.wd[s] < r - 0.05) continue; id++; L[s] = id; st.push(s);
        while (st.length) { const c = st.pop(), x = c % w; for (const nc of [c - 1, c + 1, c - w, c + w]) { if (nc < 0 || nc >= n) continue; if (Math.abs(nc % w - x) > 1) continue; if (!L[nc] && g.wd[nc] >= r - 0.05) { L[nc] = id; st.push(nc); } } }
      }
      this.comps.set(r, L); return L;
    }
    field(goal, r) { const k = r + ':' + goal; let f = this.fields.get(k); if (!f) { f = buildField(this.g, goal, r); this.fields.set(k, f); this.builds++; } return f; }
    nearest(label, r, gx, gy) { // closest cell of a component to a point (production: bounded ring search)
      const k = r + ':' + label + ':' + this.g.cell(gx, gy); let c = this.near.get(k); if (c !== undefined) return c;
      const L = this.comp(r), g = this.g; let best = 1e30; c = -1;
      for (let i = 0; i < L.length; i++) if (L[i] === label) { const dx = g.cx(i) - gx, dy = g.cy(i) - gy, d = dx * dx + dy * dy; if (d < best) { best = d; c = i; } }
      this.near.set(k, c); return c;
    }
  }

  // ---------------------------------------------------------------- sim
  const TYPES = {
    runner: { r: 0.375, speed: 4.13, accel: 1000, range: 0.1, acq: 6, dmg: 5, cd: 12, hp: 35, prio: 10, melee: true },
    blade: { r: 0.5, speed: 3.15, accel: 1000, range: 0.1, acq: 6, dmg: 8, cd: 21, hp: 150, prio: 10, melee: true },
    rifle: { r: 0.375, speed: 3.15, accel: 1000, range: 5, acq: 7, dmg: 6, cd: 15, hp: 45, prio: 10 },
    lancer: { r: 0.625, speed: 4.13, accel: 1000, range: 6, acq: 8, dmg: 13, cd: 33, hp: 160, prio: 10 },
    brute: { r: 1.0, speed: 2.95, accel: 1000, range: 1, acq: 6, dmg: 35, cd: 21, hp: 500, prio: 10, melee: true },
    dummy: { r: 1.0, speed: 2.95, accel: 1000, range: 0, acq: 0, dmg: 0, cd: 0, hp: 1e9, prio: 10 },
    post: { r: 0.375, speed: 3, accel: 1000, range: 0, acq: 0, dmg: 0, cd: 0, hp: 1e9, prio: 10 },
    slow: { r: 0.625, speed: 2.25, accel: 1000, range: 0, acq: 0, dmg: 0, cd: 0, hp: 1e9, prio: 10 },
  };
  class Sim {
    constructor(W, H) { this.grid = new Grid(W, H); this.units = []; this.tick = 0; this.structs = []; this.c = { steerU: 0, steerN: 0, steerI: 0, pairN: 0, route: 0, los: 0, mfCells: 0, mfBuilds: 0, mfStamp: 0 }; this.beliefs = {}; this.groups = 0; this.mfId = 0; this.mfDirty = false; this.sight = 9; this.P = P; this.log = []; }
    ready() { this.grid.finalize(); this.grid0 = this.grid.clone(); for (const p of [0, 1]) this.beliefs[p] = new Belief(this.grid, p); this.coarse = P.coarse !== 'full' ? new Co.Coarse(this) : null; }
    addStruct(x0, y0, x1, y1, knownTo = []) { const s = { x0, y0, x1, y1, seen: {} }; this.structs.push(s); this.grid.rect(x0, y0, x1, y1, 1); this.grid.finalize(); for (const p of knownTo) { s.seen[p] = 1; this.beliefs[p].rebuild(this, p); } }
    add(type, player, x, y) {
      const u = { id: this.units.length, type: TYPES[type], tn: type, player, x: q(x), y: q(y), vx: 0, vy: 0, ax: 0, ay: 0, pdx: 1, pdy: 0, want: 0, mode: 'idle', hold: false,
        order: { kind: 'idle' }, target: null, slot: null, side: 0, sideTtl: 0, blocked: 0, hp: TYPES[type].hp, cool: 0, dead: false, goalDist: 0,
        m: { rev: 0, wall: 0, still: 0, travel: 0, flips: 0, pushedOut: 0, stuck: 0 } };
      this.units.push(u); return u;
    }
    order(us, o) {
      const gid = ++this.groups; let cx = 0, cy = 0; for (const u of us) { cx += u.x; cy += u.y; } cx /= us.length; cy /= us.length;
      let spread = 0; for (const u of us) spread = Math.max(spread, Math.hypot(u.x - cx, u.y - cy));
      const keep = (o.kind === 'move' || o.kind === 'amove') && us.length > 1 && spread < 2.2 + 0.45 * Math.sqrt(us.length) && !o.noFormation;
      let rs = 0; for (const u of us) rs += u.type.r; rs /= us.length;
      let holdCh = false; for (const u of us) if (u.hold !== (o.kind === 'hold')) holdCh = true;
      for (const u of us) {
        this.release(u); u.target = null; u.hold = o.kind === 'hold'; u.side = 0; u.blocked = 0;
        u.order = { kind: o.kind, x: o.x, y: o.y, gx: o.x, gy: o.y, target: o.target || null, gid, n: us.length, arr: rs * Math.sqrt(us.length) * 1.4 + 0.5 };
        if (keep) { const ox = o.x + u.x - cx, oy = o.y + u.y - cy; if (this.grid.wdAt(ox, oy) > u.type.r + 0.1 && this.grid.los(o.x, o.y, ox, oy, u.type.r)) { u.order.x = ox; u.order.y = oy; u.order.spot = true; } }
        if (o.kind === 'stop' || o.kind === 'hold') u.order.kind = 'idle';
        u.mode = 'idle';
      }
      if (!keep && (o.kind === 'move' || o.kind === 'amove') && us.length > 1) this.spots(us, o, cx, cy);
      if (holdCh) for (const p of [0, 1]) this.beliefs[p].rebuild(this, p);
    }
    spots(us, o, cx, cy) { // a group ordered to one point gets distinct stopping places (hex lattice), far side filled first
      let rm = 0; for (const u of us) rm = Math.max(rm, u.type.r); const sp = 2 * rm * 1.1, n = us.length, pts = [];
      let dx = o.x - cx, dy = o.y - cy; const dl = Math.hypot(dx, dy) || 1; dx /= dl; dy /= dl;
      const span = Math.ceil(Math.sqrt(n)) + 3, cand = [];
      for (let j = -span; j <= span; j++) for (let i = -span; i <= span; i++) { const x = o.x + (i + (j & 1) * 0.5) * sp, y = o.y + j * sp * 0.866; cand.push([(x - o.x) ** 2 + (y - o.y) ** 2, x, y]); }
      cand.sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
      for (const c of cand) { if (pts.length >= n) break; if (this.grid.wdAt(c[1], c[2]) > rm + 0.1 && this.grid.los(o.x, o.y, c[1], c[2], rm)) pts.push({ x: c[1], y: c[2] }); }
      if (pts.length < n) return;
      const lat = (p) => -(p.x - o.x) * dy + (p.y - o.y) * dx, alo = (p) => (p.x - o.x) * dx + (p.y - o.y) * dy;
      const U = us.slice().sort((a, b) => lat(a) - lat(b) || a.id - b.id), S = pts.sort((a, b) => lat(a) - lat(b) || alo(a) - alo(b));
      const cols = Math.max(1, Math.round(Math.sqrt(n))), per = Math.ceil(n / cols);
      for (let c = 0; c * per < n; c++) { const uu = U.slice(c * per, (c + 1) * per).sort((a, b) => alo(b) - alo(a) || a.id - b.id), ss = S.slice(c * per, (c + 1) * per).sort((a, b) => alo(b) - alo(a));
        uu.forEach((u, k) => { u.order.x = ss[k].x; u.order.y = ss[k].y; u.order.spot = true; }); }
    }
    // ---- spatial hash (cell 2.0), deterministic: buckets filled in id order
    rebuild() { this.hash = new Map(); for (const u of this.units) { if (u.dead) continue; const k = (Math.floor(u.x / 2) << 12) | Math.floor(u.y / 2); let b = this.hash.get(k); if (!b) this.hash.set(k, b = []); b.push(u); } }
    near(u, R, out) { out.length = 0; const x0 = Math.floor((u.x - R) / 2), x1 = Math.floor((u.x + R) / 2), y0 = Math.floor((u.y - R) / 2), y1 = Math.floor((u.y + R) / 2); for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) { const b = this.hash.get((x << 12) | y); if (b) for (const o of b) if (o !== u) out.push(o); } return out; }

    // ---- layer 1: route query -> direction + remaining distance
    route(u, gx, gy, fgx, fgy) { // (fgx, fgy): the group goal whose field serves this unit (coarse modes only)
      this.c.route++;
      const B = this.beliefs[u.player], g = B.g, r = u.type.r, L = B.comp(r);
      let uc = g.cell(u.x, u.y);
      if (!L[uc]) { let best = 1e9, bc = -1; for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) { const c = uc + dy * g.w + dx; if (c >= 0 && c < L.length && L[c]) { const d = Math.hypot(g.cx(c) - u.x, g.cy(c) - u.y); if (d < best) { best = d; bc = c; } } } if (bc < 0) return { dx: 0, dy: 0, dist: 0, snapped: true, gx: u.x, gy: u.y }; uc = bc; }
      let gc = g.cell(gx, gy), snapped = false;
      if (L[gc] !== L[uc]) { gc = B.nearest(L[uc], r, gx, gy); snapped = true; gx = g.cx(gc); gy = g.cy(gc); }
      const ddx = gx - u.x, ddy = gy - u.y, dd = Math.hypot(ddx, ddy);
      if (dd < 1e-9) return { dx: 0, dy: 0, dist: 0, snapped, gx, gy };
      if (g.los(u.x, u.y, gx, gy, r)) return { dx: ddx / dd, dy: ddy / dd, dist: dd, snapped, gx, gy };
      let f, fc = gc;
      if (!this.coarse) f = B.field(gc, r);
      else { if (fgx !== undefined) { fc = g.cell(fgx, fgy); if (L[fc] !== L[uc]) fc = B.nearest(L[uc], r, fgx, fgy); }
        f = this.coarse.field(u, B, fc, r, uc, fgx !== undefined); if (!f) { u.notReady = (u.notReady || 0) + 1; return { dx: ddx / dd, dy: ddy / dd, dist: dd, snapped, gx, gy, notReady: true }; } f = f.dist; }
      let c = uc, tx = g.cx(uc), ty = g.cy(uc), seen = false;
      for (let s = 0; s < P.chain; s++) {
        let bn = -1, bd = f[c]; const x = c % g.w;
        for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { if (!dx && !dy) continue; const nx = x + dx; if (nx < 0 || nx >= g.w) continue; const nc = c + dy * g.w + dx; if (nc < 0 || nc >= f.length || f[nc] >= bd) continue; if (dx && dy && (f[c + dx] >= INF || f[c + dy * g.w] >= INF)) continue; bd = f[nc]; bn = nc; }
        if (bn < 0) break; c = bn;
        if ((s & 1) === 1 || s < 2) { if (g.los(u.x, u.y, g.cx(c), g.cy(c), r)) { tx = g.cx(c); ty = g.cy(c); seen = true; } else if (seen) break; }
      }
      const ex = tx - u.x, ey = ty - u.y, el = Math.hypot(ex, ey) || 1;
      // with a group field (coarse modes) f[uc] is the walking distance to the group goal: the remaining distance the stall
      // rule compares with the group's arrival area (CR-§7.5), so it is used as is (P-1)
      return { dx: ex / el, dy: ey / el, dist: Math.max(dd, f[uc] * CS / 10 / (1 + 0)), snapped, gx, gy };
    }

    // ---- layer 2: orders, targets, slots
    release(u) { if (u.slot) { const a = u.slot.T.arcs; const i = a.findIndex(e => e.u === u); if (i >= 0) a.splice(i, 1); u.slot = null; } }
    ringGeom(u, T) { const rho = T.type.r + u.type.r + 0.5 * u.type.range; return { rho, hw: Math.asin(Math.min(1, (u.type.r + P.slotPad) / rho)) }; }
    statics(u, T, rho) { // ring arcs unusable because of terrain or other hard bodies; refreshed every 16 ticks
      if (T.stat && T.statTick + 16 > this.tick && T.statR === u.type.r) return T.stat;
      const out = [], N = 32, tmp = [];
      this.near(T, rho + 3, tmp);
      for (let i = 0; i < N; i++) {
        const a = -Math.PI + (i + .5) * 2 * Math.PI / N, x = T.x + rho * Math.cos(a), y = T.y + rho * Math.sin(a);
        let bad = this.grid.wdAt(x, y) < u.type.r - 0.02;
        if (!bad) for (const o of tmp) { if (o === T || o.dead) continue; if (o.player !== u.player || o.hold || (o.mode === 'attack' && o.target !== T)) { if (Math.hypot(o.x - x, o.y - y) < o.type.r + u.type.r - 0.05) { bad = true; break; } } }
        if (bad) out.push({ a, hw: Math.PI / N, u: null });
      }
      T.stat = out; T.statTick = this.tick; T.statR = u.type.r; return out;
    }
    slotCands(u, T) { // evenly spaced slot centres for this attacker size; phase fixed by the first request
      const { rho, hw } = this.ringGeom(u, T); if (!T.arcs) T.arcs = [];
      const K = Math.max(1, Math.floor(Math.PI / hw)), th0 = Math.atan2(u.y - T.y, u.x - T.x);
      if (T.phase === undefined) T.phase = th0;
      const arcs = T.arcs.filter(e => e.u !== u).concat(this.statics(u, T, rho)).concat((T.deadArcs || []).filter(e => e.until > this.tick));
      const free = (c) => { for (const e of arcs) if (Math.abs(angd(c, e.a)) < e.hw + hw - 1e-6) return false; return true; };
      const gap = () => { // lattice exhausted: any angular gap wide enough for one body, packed tightly against a neighbour
        if (!P.gapFill || !arcs.length) return null; const A = arcs.slice().sort((x, y) => x.a - y.a); let best = null, bd = 1e9;
        for (let i = 0; i < A.length; i++) { const p = A[i], n = A[(i + 1) % A.length], lo = p.a + p.hw + hw + 1e-4, hi = n.a + (i + 1 === A.length ? 2 * Math.PI : 0) - n.hw - hw - 1e-4; if (hi < lo) continue;
          for (const c of [lo, hi]) { const cc = angd(c, 0), d = Math.abs(angd(cc, th0)); if (d < bd && free(cc)) { bd = d; best = cc; } } }
        return best; };
      return { rho, hw, K, th0, free, gap };
    }
    slotReq(u, T) {
      const { rho, hw, K, th0, free, gap } = this.slotCands(u, T);
      let best = null, bd = 1e9;
      for (let i = 0; i < K; i++) { const c = angd(T.phase + i * 2 * Math.PI / K, 0), d = Math.abs(angd(c, th0)); if (d < bd - 1e-9 && free(c)) { bd = d; best = c; } }
      if (best === null) best = gap();
      if (best === null) { // steal the reservation of a unit that is much farther from its slot than we would be
        let gain = 2.0, ev = null;
        for (const e of T.arcs) { if (e.anch || e.u === u || e.hw < hw - 1e-6) continue; const sx = T.x + rho * Math.cos(e.a), sy = T.y + rho * Math.sin(e.a); const mine = Math.hypot(sx - u.x, sy - u.y), theirs = Math.hypot(sx - e.u.x, sy - e.u.y); if (theirs - mine > gain) { gain = theirs - mine; ev = e; } }
        if (!ev) return false; best = ev.a; this.release(ev.u);
      }
      this.release(u); const e = { a: best, hw, u, anch: false }; T.arcs.push(e); u.slot = { T, e, rho }; return true;
    }
    capacityLeft(u, T) { const { K, free, gap } = this.slotCands(u, T); for (let i = 0; i < K; i++) if (free(angd(T.phase + i * 2 * Math.PI / K, 0))) return true; return gap() !== null; }
    acquire(u, R, wantFree) { // nearest enemy; melee prefers targets that still have ring capacity
      let best = null, bs = 1e9; const tmp = this.near(u, R + 2, []);
      for (const o of tmp) {
        if (o.player === u.player || o.dead) continue; const d = Math.hypot(o.x - u.x, o.y - u.y) - o.type.r; if (d > R) continue;
        let s = d; if (u.type.melee && P.slots) { if (!this.capacityLeft(u, o)) { if (wantFree) continue; s += 100; } }
        if (s < bs - 1e-9) { bs = s; best = o; }
      }
      return best;
    }
    goTo(u, x, y, stopAt, fgx, fgy) {
      const rt = this.route(u, x, y, fgx, fgy); u.rt = rt;
      if (rt.dist <= stopAt) return true;
      u.pdx = rt.dx; u.pdy = rt.dy; u.want = Math.min(u.type.speed, (rt.dist - stopAt) / DT + 0.2); u.goalDist = rt.dist; u.mode = 'move'; return false;
    }
    pursue(u, T) {
      const d = Math.hypot(T.x - u.x, T.y - u.y), reach = T.type.r + u.type.r + u.type.range;
      let inRange = d <= reach + (u.mode === 'attack' ? 0.12 : 0.02);
      if (u.type.melee && P.mfield && !(inRange && u.mode === 'attack')) { if (u.mode === 'attack') { this.release(u); this.mfDirty = true; } return this.seek(u, T); }
      if (inRange && u.type.melee && P.slots && u.mode !== 'attack') { // melee: settle on the slot first so the ring packs tightly
        if (!u.slot || u.slot.T !== T) this.slotReq(u, T);
        if (u.slot && u.slot.T === T) { const sx = T.x + u.slot.rho * Math.cos(u.slot.e.a), sy = T.y + u.slot.rho * Math.sin(u.slot.e.a); if (Math.hypot(sx - u.x, sy - u.y) > 0.2 && u.blocked < 8) inRange = false; }
      }
      if (inRange) { // in range: anchor and fight
        if (u.type.melee && P.slots) { const { rho, hw } = this.ringGeom(u, T), a = Math.atan2(u.y - T.y, u.x - T.x); if (!u.slot || u.slot.T !== T || !u.slot.e.anch || Math.abs(angd(u.slot.e.a, a)) > 0.05) { this.release(u); if (!T.arcs) T.arcs = []; for (const e of T.arcs.slice()) if (!e.anch && Math.abs(angd(e.a, a)) < e.hw + hw - 0.02) this.release(e.u); const e = { a, hw, u, anch: true }; T.arcs.push(e); u.slot = { T, e, rho }; } }
        if (u.mode !== 'attack') this.mfDirty = true;
        u.mode = 'attack'; u.want = 0; u.waitT = 0;
        if (u.cool <= 0 && u.type.dmg > 0) { T.hp -= u.type.dmg; u.cool = u.type.cd; if (T.hp <= 0) this.kill(T); }
        return;
      }
      let gx = T.x, gy = T.y; u.noDetour = false; u.sideHint = 0;
      if (u.type.melee && P.slots) {
        if (!u.slot || u.slot.T !== T) { if (!this.slotReq(u, T)) { // ring full: look elsewhere, else queue calmly
            if ((u.id + this.tick) % 8 === 0 && u.order.kind !== 'attack') { const o = this.acquire(u, u.type.acq + 6, true); if (o && o !== T) { u.target = o; return this.pursue(u, o); } }
            u.noDetour = true; u.waitT = (u.waitT || 0) + 1;
            if (d <= reach + 2 * u.type.r + 1.2 || u.blocked > 4 || (u.pm === 'wait' && d <= reach + 8)) { u.mode = 'wait'; u.want = 0; u.blocked = 0; return; }
          } }
        if (u.slot) { const e = u.slot.e, lead = Math.min(1, d / u.type.speed) * P.lead; gx = T.x + T.ax * lead + u.slot.rho * Math.cos(e.a); gy = T.y + T.ay * lead + u.slot.rho * Math.sin(e.a); const da = angd(e.a, Math.atan2(u.y - T.y, u.x - T.x)); u.sideHint = Math.abs(da) > 0.15 ? (da > 0 ? -1 : 1) : 0;
          for (const st of this.statics(u, T, u.slot.rho)) if (Math.abs(angd(st.a, e.a)) < st.hw + e.hw * 0.5) { u.noProg = 99; break; }
          const sd = Math.hypot(gx - u.x, gy - u.y); // watchdog: a slot we make no progress towards is unusable for a while
          if (u.slotBest === undefined || u.slotFor !== e || sd < u.slotBest - 0.2) { u.slotBest = sd; u.slotFor = e; u.noProg = 0; } else u.noProg++;
          if (u.noProg > 40) { u.fails = (u.fails || 0) + 1; (T.deadArcs = T.deadArcs || []).push({ a: e.a, hw: e.hw * 0.6, u: null, until: this.tick + 120 * Math.min(8, u.fails) }); this.release(u); u.blocked = 0; u.slotBest = undefined; } }
      }
      let arrived = this.goTo(u, gx, gy, 0.03);
      if (u.rt.snapped && u.slot) { this.release(u); arrived = this.goTo(u, T.x, T.y, 0.03); }
      if (arrived) { u.mode = 'wait'; u.want = 0; } // nearest reachable point, target not in range: stand
      else if (u.rt.snapped && !u.type.melee) { /* walking to the nearest reachable point */ }
    }
    // ---- melee engagement field: walking distance to the nearest free attack place, shared by all seekers of one kind
    seek(u, T) {
      const exp = u.order.kind === 'attack'; u.seekKey = u.player + ':' + u.tn + ':' + (exp ? T.id : 'a'); u.seekT = exp ? T : null;
      const F = this.mf.get(u.seekKey), tk = F && u.ticket === F.id ? this.mfQuery(F, u) : null;
      if (tk && !tk.slot.T.dead) {
        const sl = tk.slot, TT = sl.T; u.target = TT; u.waitT = 0;
        const dT = Math.hypot(TT.x - u.x, TT.y - u.y), reach = TT.type.r + u.type.r + u.type.range, lead = Math.min(1, dT / u.type.speed) * P.lead;
        const sx = TT.x + sl.rho * Math.cos(sl.a), sy = TT.y + sl.rho * Math.sin(sl.a), sd = Math.hypot(sx - u.x, sy - u.y);
        if (sl.rank) { if (sd <= (u.pm === 'wait' && Math.hypot(TT.ax, TT.ay) < 0.3 ? 0.7 : 0.2) || u.blocked >= 6) { u.mode = 'wait'; u.want = 0; if (u.pm !== 'wait') u.blocked = 0; return; } }
        else if (dT <= reach + 0.02 && (sd <= 0.2 || u.blocked >= 8)) { u.mode = 'move'; return this.pursue2(u, TT); }
        let dx = tk.dx, dy = tk.dy, dist = tk.dist;
        if (tk.direct) { const gx = sx + TT.ax * lead, gy = sy + TT.ay * lead, gl = Math.hypot(gx - u.x, gy - u.y) || 1; dx = (gx - u.x) / gl; dy = (gy - u.y) / gl; dist = gl; }
        u.pdx = dx; u.pdy = dy; u.want = Math.min(u.type.speed, dist / DT + 0.2); u.goalDist = dist; u.mode = 'move'; u.rt = { snapped: false }; u.fg = true; return;
      }
      // no place for this unit right now: queue calmly
      const d = Math.hypot(T.x - u.x, T.y - u.y), reach = T.type.r + u.type.r + u.type.range;
      u.noDetour = true; u.waitT = (u.waitT || 0) + 1;
      if (d <= reach + 2 * u.type.r + 1.2 || u.blocked > 4 || (u.pm === 'wait' && d <= reach + 8)) { u.mode = 'wait'; u.want = 0; u.blocked = 0; return; }
      if (this.goTo(u, T.x, T.y, 0.03)) { u.mode = 'wait'; u.want = 0; }
    }
    pursue2(u, T) { // anchor on T now
      const { rho, hw } = this.ringGeom(u, T), a = Math.atan2(u.y - T.y, u.x - T.x); this.release(u); if (!T.arcs) T.arcs = []; const e = { a, hw, u, anch: true }; T.arcs.push(e); u.slot = { T, e, rho };
      this.mfDirty = true; u.mode = 'attack'; u.want = 0; u.waitT = 0; u.target = T;
      if (u.cool <= 0 && u.type.dmg > 0) { T.hp -= u.type.dmg; u.cool = u.type.cd; if (T.hp <= 0) this.kill(T); }
    }
    meleeFields() {
      if (!this.mf) this.mf = new Map(); const groups = new Map();
      for (const u of this.units) { if (u.dead || !u.seekKey) continue; let g = groups.get(u.seekKey); if (!g) groups.set(u.seekKey, g = []); g.push(u); u.seekKey = null; }
      for (const [key, S] of groups) { const F = this.mf.get(key); let stale = this.mfDirty; if (F && !stale) for (const e of F.E) if (Math.abs(e[0].x - e[1]) + Math.abs(e[0].y - e[2]) > 0.25) { stale = true; break; }
        if (!F || this.tick - F.tick >= P.mfEvery || (stale && this.tick - F.tick >= 2)) this.mf.set(key, this.buildMF(S)); }
      for (const key of [...this.mf.keys()]) if (!groups.has(key)) this.mf.delete(key);
      this.mfDirty = false;
    }
    freePlaces(u0, T) { // attack places on T's ring that no hard body occupies: evenly spaced ones first, else packed into the gaps
      const { rho, hw } = this.ringGeom(u0, T), arcs = (T.arcs || []).filter(e => e.anch).concat(this.statics(u0, T, rho));
      const free = (c) => { for (const e of arcs) if (Math.abs(angd(c, e.a)) < e.hw + hw - 1e-6) return false; return true; };
      const K = Math.max(1, Math.floor(Math.PI / hw)), out = []; if (T.phase === undefined) T.phase = Math.atan2(u0.y - T.y, u0.x - T.x);
      for (let i = 0; i < K; i++) { const c = angd(T.phase + i * 2 * Math.PI / K, 0); if (free(c)) out.push(c); }
      if (!out.length && arcs.length) { const A = arcs.slice().sort((x, y) => x.a - y.a);
        for (let i = 0; i < A.length; i++) { const p = A[i], n = A[(i + 1) % A.length], lo = p.a + p.hw + hw + 1e-4, hi = n.a + (i + 1 === A.length ? 2 * Math.PI : 0) - n.hw - hw - 1e-4;
          for (let c = lo; c <= hi; c += 2 * hw + 1e-4) out.push(angd(c, 0)); } }
      return out.map(a => ({ T, a, rho, x: T.x + rho * Math.cos(a), y: T.y + rho * Math.sin(a) }));
    }
    buildMF(S) {
      const u0 = S[0], r = u0.type.r, pl = u0.player, g = this.beliefs[pl].g, c = 0.25; let E = [];
      if (u0.seekT) { if (!u0.seekT.dead) E = [u0.seekT]; } else for (const o of this.units) { if (o.dead || o.player === pl) continue; for (const s of S) if (Math.hypot(o.x - s.x, o.y - s.y) - o.type.r <= s.type.acq + 8) { E.push(o); break; } }
      const F = { id: ++this.mfId, tick: this.tick, c, slots: [], nx: 0, ny: 0, E: E.map(o => [o, o.x, o.y]) }; if (!E.length) return F;
      let x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9; for (const o of S.concat(E)) { x0 = Math.min(x0, o.x); y0 = Math.min(y0, o.y); x1 = Math.max(x1, o.x); y1 = Math.max(y1, o.y); }
      x0 = Math.max(0, Math.floor(x0 - 5)); y0 = Math.max(0, Math.floor(y0 - 5)); x1 = Math.min(g.W, Math.ceil(x1 + 5)); y1 = Math.min(g.H, Math.ceil(y1 + 5));
      const nx = Math.round((x1 - x0) / c), ny = Math.round((y1 - y0) / c), occ = new Uint8Array(nx * ny), occ2 = new Uint8Array(nx * ny);
      F.x0 = x0; F.y0 = y0; F.nx = nx; F.ny = ny; F.occ = occ; F.occ2 = occ2; this.c.mfBuilds++; this.c.mfStamp += nx * ny;
      for (let j = 0; j < ny; j++) for (let i = 0; i < nx; i++) { const w = g.wdAt(x0 + (i + .5) * c, y0 + (j + .5) * c); if (w < r - 0.02) occ[j * nx + i] = 1; if (w < r + 0.1) occ2[j * nx + i] = 1; }
      for (const o of this.units) { if (o.dead || !(o.player !== pl || o.hold || o.mode === 'attack')) continue; const R = o.type.r + r - 0.06, R2 = R + 0.2, i0 = Math.max(0, Math.floor((o.x - R2 - x0) / c)), i1 = Math.min(nx - 1, Math.floor((o.x + R2 - x0) / c)), j0 = Math.max(0, Math.floor((o.y - R2 - y0) / c)), j1 = Math.min(ny - 1, Math.floor((o.y + R2 - y0) / c));
        for (let j = j0; j <= j1; j++) for (let i = i0; i <= i1; i++) { const dx = x0 + (i + .5) * c - o.x, dy = y0 + (j + .5) * c - o.y, dd = dx * dx + dy * dy; if (dd < R * R) occ[j * nx + i] = 1; if (dd < R2 * R2) occ2[j * nx + i] = 1; } }
      const heap = [], push = (d, k) => { let i = heap.length; heap.push([d, k]); while (i > 0) { const p = (i - 1) >> 1; if (heap[p][0] < d || (heap[p][0] === d && heap[p][1] <= k)) break; heap[i] = heap[p]; i = p; } heap[i] = [d, k]; };
      const pop = () => { const top = heap[0], last = heap.pop(); if (heap.length) { let i = 0; for (;;) { let l = 2 * i + 1, m = l + 1; if (l >= heap.length) break; if (m < heap.length && (heap[m][0] < heap[l][0] || (heap[m][0] === heap[l][0] && heap[m][1] < heap[l][1]))) l = m; if (last[0] < heap[l][0] || (last[0] === heap[l][0] && last[1] <= heap[l][1])) break; heap[i] = heap[l]; i = l; } heap[i] = last; } return top; };
      for (const T of E) for (const sl of this.freePlaces(u0, T)) { const i = Math.floor((sl.x - x0) / c), j = Math.floor((sl.y - y0) / c); if (i < 0 || j < 0 || i >= nx || j >= ny) continue; sl.k = j * nx + i; occ[sl.k] = 0; F.slots.push(sl); }
      const dijk = (src, need) => { const dist = new Int32Array(nx * ny).fill(INF), label = new Int16Array(nx * ny).fill(-1); heap.length = 0; let left = need.size;
        for (const si of src) { const k = F.slots[si].k; if (dist[k] > 0) { dist[k] = 0; label[k] = si; push(0, k); } }
        while (heap.length && left > 0) { const [d, k] = pop(); if (d > dist[k]) continue; this.c.mfCells++; if (need.has(k)) left--; const i = k % nx, j = (k - i) / nx;
          for (let dj = -1; dj <= 1; dj++) for (let di = -1; di <= 1; di++) { if (!di && !dj) continue; const ii = i + di, jj = j + dj; if (ii < 0 || jj < 0 || ii >= nx || jj >= ny) continue; const n = jj * nx + ii; if (occ[n]) continue; if (di && dj && (occ[k + di] || occ[k + dj * nx])) continue; const nd = d + (di && dj ? 14 : 10); if (nd < dist[n]) { dist[n] = nd; label[n] = label[k]; push(nd, n); } } }
        return { dist, label }; };
      // each free place goes to the unit with the shortest walk to it; units that lose out try the remaining places in the next round
      let free = F.slots.map((_, i) => i), pend = S.slice(); F.rounds = [];
      for (let r = 0; r < P.mfRounds && free.length && pend.length; r++) {
        const need = new Set(); for (const u of pend) { const i = Math.floor((u.x - x0) / c), j = Math.floor((u.y - y0) / c); for (let dj = -4; dj <= 4; dj++) for (let di = -4; di <= 4; di++) { const ii = i + di, jj = j + dj; if (ii >= 0 && jj >= 0 && ii < nx && jj < ny && !occ[jj * nx + ii]) need.add(jj * nx + ii); } }
        const R = dijk(free, need); F.rounds.push(R); const taken = new Set(), spill = [];
        const ds = pend.map(u => { const [k, d] = this.mfCell(F, R, u.x, u.y); return [d, u, k]; }).sort((a, b) => a[0] - b[0] || a[1].id - b[1].id);
        const last = r === P.mfRounds - 1; let extra = free.length;
        for (const [d, u, k] of ds) { if (d >= INF) continue; const sl = R.label[k]; if (!taken.has(sl)) { taken.add(sl); u.ticket = F.id; u.mfRound = r; extra--; } else if (last && extra > 0 && P.mfSpill) { u.ticket = F.id; u.mfRound = r; extra--; } else spill.push(u); }
        free = free.filter(i => !taken.has(i)); pend = spill;
      }
      // units left over get a reserved standing place in the rows behind the attackers
      for (let rank = 2; rank <= P.mfRanks && pend.length; rank++) { const first = F.slots.length, acc = [];
        for (const T of E) { const rho = this.ringGeom(u0, T).rho + (rank - 1) * (2 * r + 0.08), K = Math.max(1, Math.floor(Math.PI / Math.asin(Math.min(1, (r + P.slotPad) / rho))));
          for (let i = 0; i < K; i++) { const a = angd((T.phase || 0) + i * 2 * Math.PI / K, 0), x = T.x + rho * Math.cos(a), y = T.y + rho * Math.sin(a), ci = Math.floor((x - x0) / c), cj = Math.floor((y - y0) / c);
            if (ci < 0 || cj < 0 || ci >= nx || cj >= ny || occ[cj * nx + ci]) continue; let ok = true; for (const q of acc) if (Math.abs(q.x - x) < 2 * r && Math.abs(q.y - y) < 2 * r && Math.hypot(q.x - x, q.y - y) < 2 * r - 0.02) { ok = false; break; }
            if (ok) { const sl = { T, a, rho, x, y, rank, k: cj * nx + ci }; acc.push(sl); F.slots.push(sl); } } }
        let free = acc.map((_, i) => first + i);
        for (let r2 = 0; r2 < 2 && free.length && pend.length; r2++) {
          const need = new Set(); for (const u of pend) { const i = Math.floor((u.x - x0) / c), j = Math.floor((u.y - y0) / c); for (let dj = -4; dj <= 4; dj++) for (let di = -4; di <= 4; di++) { const ii = i + di, jj = j + dj; if (ii >= 0 && jj >= 0 && ii < nx && jj < ny && !occ[jj * nx + ii]) need.add(jj * nx + ii); } }
          const R = dijk(free, need), ri = F.rounds.length; F.rounds.push(R); const taken = new Set(), spill = [];
          const ds = pend.map(u => { const [k, d] = this.mfCell(F, R, u.x, u.y); return [d, u, k]; }).sort((a, b) => a[0] - b[0] || a[1].id - b[1].id);
          let extra = free.length;
          for (const [d, u, k] of ds) { if (d >= INF) continue; const sl = R.label[k]; if (!taken.has(sl)) { taken.add(sl); u.ticket = F.id; u.mfRound = ri; extra--; } else if (r2 === 1 && extra > 0) { u.ticket = F.id; u.mfRound = ri; extra--; } else spill.push(u); }
          free = free.filter(i => !taken.has(i)); pend = spill; }
      }
      return F;
    }
    mfCell(F, R, x, y) { // cell of a position, or the best free neighbour if the unit stands in a stamped cell
      if (!F.nx) return [-1, INF]; const i = Math.floor((x - F.x0) / F.c), j = Math.floor((y - F.y0) / F.c); if (i < 0 || j < 0 || i >= F.nx || j >= F.ny) return [-1, INF];
      let k = j * F.nx + i; if (R.dist[k] < INF) return [k, R.dist[k]]; let bd = INF, bk = -1;
      for (let dj = -4; dj <= 4; dj++) for (let di = -4; di <= 4; di++) { const ii = i + di, jj = j + dj; if (ii < 0 || jj < 0 || ii >= F.nx || jj >= F.ny) continue; const n = jj * F.nx + ii, d = R.dist[n]; if (d < INF && d + 10 * Math.hypot(di, dj) < bd) { bd = Math.round(d + 10 * Math.hypot(di, dj)); bk = n; } }
      return [bk, bd];
    }
    mfLos(F, x0, y0, x1, y1, trim) { const dx = x1 - x0, dy = y1 - y0, L = Math.hypot(dx, dy), n = Math.ceil(L / 0.12), n1 = trim ? n - 4 : n; for (let s = 3; s <= n1; s++) { const x = x0 + dx * s / n, y = y0 + dy * s / n, i = Math.floor((x - F.x0) / F.c), j = Math.floor((y - F.y0) / F.c); if (i < 0 || j < 0 || i >= F.nx || j >= F.ny || F.occ2[j * F.nx + i]) return false; } return true; }
    mfQuery(F, u) {
      const R = F.rounds && F.rounds[u.mfRound]; if (!R) return null; let [k, d0] = this.mfCell(F, R, u.x, u.y); if (k < 0 || d0 >= INF) return null; const nx = F.nx, slot = F.slots[R.label[k]];
      if (this.mfLos(F, u.x, u.y, slot.x, slot.y, true)) return { slot, direct: true };
      let tx = 0, ty = 0, seen = false, first = true;
      for (let s = 0; s < 48; s++) { let bn = -1, bd = R.dist[k]; const i = k % nx;
        for (let dj = -1; dj <= 1; dj++) for (let di = -1; di <= 1; di++) { if (!di && !dj) continue; const ii = i + di; if (ii < 0 || ii >= nx) continue; const n = k + dj * nx + di; if (n < 0 || n >= R.dist.length || R.dist[n] >= bd) continue; if (di && dj && (F.occ[k + di] || F.occ[k + dj * nx])) continue; bd = R.dist[n]; bn = n; }
        if (bn < 0) break; k = bn; const cx = F.x0 + (k % nx + .5) * F.c, cy = F.y0 + (Math.floor(k / nx) + .5) * F.c;
        if (first) { tx = cx; ty = cy; first = false; }
        if (this.mfLos(F, u.x, u.y, cx, cy)) { tx = cx; ty = cy; seen = true; } else if (seen || s > 6) break; }
      if (first) return { slot, direct: true };
      const ex = tx - u.x, ey = ty - u.y, el = Math.hypot(ex, ey) || 1; return { slot, direct: false, dx: ex / el, dy: ey / el, dist: Math.max(el, d0 * F.c / 10) };
    }
    kill(T) { T.dead = true; this.mfDirty = true; if (T.hold) for (const p of [0, 1]) this.beliefs[p].rebuild(this, p); for (const u of this.units) { if (u.target === T) { u.target = null; if (u.mode === 'attack' || u.mode === 'wait') u.mode = 'idle'; } if (u.slot && u.slot.T === T) u.slot = null; if (u.order.target === T) u.order = { kind: 'idle' }; } if (T.arcs) for (const e of T.arcs) if (e.u) e.u.slot = null; }
    think(u) {
      u.want = 0; u.noDetour = false; u.sideHint = 0; u.fg = false; const o = u.order; if (u.cool > 0) u.cool--;
      if (u.target && u.target.dead) u.target = null;
      if (u.hold) { u.mode = 'idle'; const T = u.type.dmg ? this.acquire(u, u.type.range + u.type.r, false) : null; if (T && u.cool <= 0) { T.hp -= u.type.dmg; u.cool = u.type.cd; if (T.hp <= 0) this.kill(T); } return; }
      if (o.kind === 'attack') { if (!o.target || o.target.dead) { u.order = { kind: 'idle' }; u.mode = 'idle'; return; } u.target = o.target; return this.pursue(u, o.target); }
      if (o.kind === 'idle' || o.kind === 'amove') {
        if (u.type.dmg > 0) {
          if (!u.target && (u.id + this.tick) % 4 === 0) { const T = this.acquire(u, u.type.acq, false); if (T) { u.target = T; u.leashX = u.x; u.leashY = u.y; } }
          else if (u.target && u.mode !== 'attack' && P.retarget && !(u.type.melee && P.mfield) && (u.id + this.tick) % 8 === 0) { const T = this.acquire(u, u.type.acq, false), sc = (o) => Math.hypot(o.x - u.x, o.y - u.y) - o.type.r + (u.type.melee && P.slots && !this.capacityLeft(u, o) ? 100 : 0);
            if (T && T !== u.target && sc(T) < sc(u.target) - 0.5) { this.release(u); u.target = T; } }
          if (u.target) { if (Math.hypot(u.x - u.leashX, u.y - u.leashY) > 21) { u.target = null; this.release(u); } else return this.pursue(u, u.target); }
        }
        if (o.kind === 'idle') { if (u.mode !== 'idle') { u.mode = 'idle'; this.release(u); } return; }
      }
      // move / amove travel
      this.release(u);
      if (this.goTo(u, o.x, o.y, 0.08, o.gx, o.gy)) this.arrive(u);
      else if (u.blocked > (u.rt.snapped ? 12 : 25) && u.rt.dist < o.arr) this.arrive(u); // stalled inside the group's arrival area (or next to a substitute goal): that counts as there
    }
    arrive(u) { u.order = { kind: 'idle', gid: u.order.gid, arrived: true }; u.mode = 'idle'; u.want = 0; u.side = 0; u.blocked = 0; }

    // ---- layer 3: steering. Blocked-direction intervals + side commitment (VFH+/tangent style)
    steer(u) {
      u.nvx = 0; u.nvy = 0; if (u.want <= 0 || u.mode !== 'move') { u.sideTtl = 0; u.side = 0; u.ep = null; return; }
      if (u.ep && (u.ep.gid !== u.order.gid || u.ep.T !== u.target)) { u.ep = null; u.trapUntil = 0; u.trapK = 0; }
      if (u.fg) { u.ep = null; u.trapUntil = 0; }
      if (u.trapUntil > this.tick) { u.mode = 'wait'; return; } // boxed in by bodies that will not move: stand calmly, retry later
      let speed = u.want; const pa = Math.atan2(u.pdy, u.pdx), ur = u.type.r, iv = [];
      const nb = this.near(u, P.look + ur + 1.3, this._nb || (this._nb = []));
      let arriveHere = false, hitAny = false, hitHard = false, hitMin = 1e9;
      this.c.steerU++;
      for (const o of nb) {
        this.c.steerN++; const cx = o.x - u.x, cy = o.y - u.y, d = Math.hypot(cx, cy); let R = ur + o.type.r + P.margin; if (d - R > P.look) continue; this.c.steerI++;
        let kind; // 1 hard, 2 soft (pushable or moving-crossing), 3 follow
        const friend = o.player === u.player; let onc = false, push = false;
        if (o === u.target) { kind = 1; R = ur + o.type.r - 0.01; }
        else if (!friend || o.hold || o.mode === 'attack') { kind = 1; if (!friend && o.ax * u.pdx + o.ay * u.pdy < -0.3 * Math.hypot(o.ax, o.ay) - 1e-9) onc = true; }
        else if (o.mode !== 'move') { kind = 2; push = true; }
        else {
          const dot = o.pdx * u.pdx + o.pdy * u.pdy;
          if (dot > 0.5) { kind = (u.type.speed > 1.15 * o.type.speed) ? 2 : (o.blocked > 12 ? 2 : 3); }
          else { kind = 2; onc = dot < -0.3; if (!onc && d > R + 0.8) continue; }
        }
        if (kind === 1 && u.fg && P.mfHard) continue;
        if (o.hold && o !== u.target && P.routeOwnsHold) continue; // holders are in the route grid; steering must not second-guess the route
        const th = angd(Math.atan2(cy, cx), pa);
        if (kind === 3 || !P.steering) {
          if (!P.follow) continue;
          const hw = Math.asin(Math.min(1, (ur + o.type.r) / Math.max(d, 1e-6))), gap = d - ur - o.type.r;
          if (Math.abs(th) < hw * 0.8 && gap < P.followGap) { const cap = Math.max(P.creep * u.type.speed, Math.max(0, o.ax * u.pdx + o.ay * u.pdy) + Math.max(0, gap + P.soft * (ur + o.type.r) * 0.5) * 6); if (cap < speed) speed = cap; }
          continue;
        }
        let hitO = false;
        { // truncated test: does the straight run to the goal actually reach this body?
          const Rt = kind === 1 ? ur + o.type.r - 0.02 : R, along = cx * u.pdx + cy * u.pdy, perp = Math.abs(cx * u.pdy - cy * u.pdx);
          if (perp < Rt && along > 0) { const hit = along - Math.sqrt(Rt * Rt - perp * perp); if (hit < Math.min(u.goalDist - 0.02, P.look)) { hitO = true; if (hit < hitMin) hitMin = hit; } }
        }
        if (hitO && friend && o.trapUntil > this.tick && o.order.gid === u.order.gid && d < R + 0.3) { u.trapUntil = o.trapUntil; u.mode = 'wait'; u.ep = null; return; }
        if (push && (u.order.kind === 'move' || (u.order.kind === 'amove' && !u.target)) && d < R + 0.15 && Math.hypot(u.order.x - o.x, u.order.y - o.y) < o.type.r + ur * 0.8) arriveHere = true;
        if (push && (!u.order.spot || (u.rt && u.rt.snapped)) && o.order.arrived && o.order.gid === u.order.gid && u.order.kind === 'move' && u.goalDist < u.order.arr) { // goal area already taken by my own group: stop behind it
          if (hitO && d < R + 0.2) arriveHere = true; if (hitO) continue; }
        if (hitO) { hitAny = true; if (kind === 1) { hitHard = true; u.hardSeen = this.tick; } }
        const hw = d <= R ? Math.PI / 2 : Math.asin(R / d);
        let lo = th - hw, hi = th + hw; const fl = (push ? 1 : 0) | (onc ? 2 : 0) | (kind === 1 ? 4 : 0);
        if (lo < -Math.PI) { iv.push([lo + 2 * Math.PI, Math.PI, fl]); lo = -Math.PI; } if (hi > Math.PI) { iv.push([-Math.PI, hi - 2 * Math.PI, fl]); hi = Math.PI; }
        iv.push([lo, hi, fl]);
      }
      if (arriveHere) { this.arrive(u); return; }
      let ang = 0, blockedNow = false;
      if (hitAny && u.noDetour) { speed = 0; u.mode = 'wait'; } // queued unit: never wanders, just waits its turn
      else if (hitAny) {
        iv.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
        const merged = (hardOnly) => { let lo = 1, hi = -1, fl = 0; // union of blocked arcs connected to direction 0
          for (let pass = 0; pass < 2; pass++) for (const e of iv) { if (hardOnly && !(e[2] & 4)) continue; if (lo > hi) { if (e[0] <= 0 && e[1] >= 0) { lo = e[0]; hi = e[1]; fl |= e[2]; } } else if (e[0] <= hi + 0.02 && e[1] >= lo - 0.02) { if (e[0] < lo) lo = e[0]; if (e[1] > hi) hi = e[1]; fl |= e[2]; } }
          return lo <= hi ? [lo - 0.03, hi + 0.03, fl] : null; };
        const feas = (a) => { if (Math.abs(a) > 3.0) return false; const dx = Math.cos(pa + a), dy = Math.sin(pa + a); return this.grid.wdAt(u.x + dx * 0.5, u.y + dy * 0.5) >= ur - 0.03 && this.grid.wdAt(u.x + dx * 1.1, u.y + dy * 1.1) >= ur - 0.03; };
        const pick = (m, lim) => { // choose a side of a blocked arc, honouring the committed side; 0 = no usable side
          const wL = feas(m[1]), wR = feas(m[0]), fL = wL && m[1] <= lim, fR = wR && -m[0] <= lim; let s = u.side;
          if (s === 1 && !fL) s = (!wL && fR) ? -1 : 0; else if (s === -1 && !fR) s = (!wR && fL) ? 1 : 0;
          if (u.side && !s) return 0;
          if (s === 0 && (fL || fR)) { if (fL && fR) { let cl = m[1], cr = -m[0]; if (u.sideHint) { if (u.sideHint > 0) cl -= 0.6; else cr -= 0.6; } else if ((m[2] & 2) && P.rightBias) cr -= 1.0; s = cl < cr - 1e-9 ? 1 : -1; } else s = fL ? 1 : -1; }
          return s; };
        const all = merged(false), hard = hitHard ? merged(true) : null;
        let s = 0, use = null;
        // 1) walk around everything if that is a modest detour  2) else walk around hard bodies only and shoulder through soft ones
        if (all) { s = pick(all, (all[2] & 4) && !(all[2] & 1) ? 3.0 : (u.side ? P.softMax + 0.3 : P.softMax)); use = all; }
        if (!s && hard) { s = pick(hard, 3.0); use = hard; }
        if (s) { if (u.side && s !== u.side) { u.m.flips++; if (u.ep) u.ep.flips++; } ang = s > 0 ? use[1] : use[0]; u.side = s; u.sideTtl = P.commitTtl; blockedNow = true;
          if ((use[2] & 4) && !u.ep && P.bug) u.ep = { hit: u.goalDist, x: u.x, y: u.y, far: false, flips: 0, boxed: 0, gid: u.order.gid, T: u.target }; if (u.ep) u.ep.boxed = 0; }
        else if (hard) { speed = 0; if (u.ep) u.ep.boxed++; else u.ep = { hit: u.goalDist, x: u.x, y: u.y, far: false, flips: 0, boxed: 1, gid: u.order.gid, T: u.target }; } // boxed in by bodies we may not push
        /* else: only soft bodies ahead and no cheap way round -> go straight, contact resolution pushes them */
      }
      if (u.ep) { // walking round immovable bodies: keep the side until we are nearer the goal than where the block began (Bug rule)
        const ep = u.ep, dd = Math.hypot(u.x - ep.x, u.y - ep.y); if (dd > 2.5) ep.far = true;
        if (!hitAny && u.goalDist < ep.hit - 0.3) { u.ep = null; u.trapK = 0; }
        else if ((ep.far && dd < 0.6) || ep.flips >= 2 || ep.boxed > 35) { u.trapK = (u.trapK || 0) + 1; u.trapUntil = this.tick + 50 * (1 << Math.min(6, u.trapK)) + (u.id * 7) % 23; u.ep = null; u.side = -u.side; u.mode = 'wait'; u.m.traps = (u.m.traps || 0) + 1; return; }
        else u.sideTtl = P.commitTtl;
      }
      if (!blockedNow && !u.ep && u.side && --u.sideTtl <= 0) u.side = 0;
      const a = pa + ang; u.nvx = Math.cos(a) * speed; u.nvy = Math.sin(a) * speed;
    }

    // ---- layer 4: contacts (Gauss-Seidel over id-sorted pairs) + layer 5: terrain clamp
    mob(u, o) { // how movable u is when in contact with o
      if (u.hold) return 0;
      if (u.player !== o.player) return u.mode === 'move' && u.want > 0 ? 1 : 0;
      if (u.mode === 'attack') return -1; // friends may only slide an anchored attacker along its ring (see shove)
      if (u.mode === 'move' && !u.noDetour && o.mode !== 'move' && o.mode !== 'attack') return 2.5 / u.type.prio; // movers shoulder idle/queued friends aside
      return 10 / u.type.prio;
    }
    contacts() { this.pairPass(3, false); this.clamp(); this.pairPass(1, true); this.clamp(); }
    pairPass(iters, pinned) { // pinned pass: a unit the terrain just held back is immovable, so its neighbour gives way instead of squeezing past
      const us = this.units, tmp = [];
      for (let it = 0; it < iters; it++) for (const a of us) {
        if (a.dead) continue; this.near(a, a.type.r + 1.3, tmp);
        for (const b of tmp) {
          this.c.pairN++; if (b.id < a.id || b.dead) continue;
          let dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy), R = a.type.r + b.type.r;
          const friends = a.player === b.player;
          if (friends && a.mode === 'move' && b.mode === 'move') R *= 1 - P.soft;
          if (d >= R) continue;
          if (d < 1e-6) { dx = ((a.id * 7 + b.id) % 2) ? 1 : -1; dy = 0.37; d = Math.hypot(dx, dy); }
          const nx = dx / d, ny = dy / d; let pen = R - d;
          let ma = this.mob(a, b), mb = this.mob(b, a);
          const ta = ma < 0, tb = mb < 0, both = ta && tb; if (ta) ma = both ? 1 : P.nudge; if (tb) mb = both ? 1 : P.nudge;
          if (pinned) { if (a.wallHit && !b.wallHit) { if (b.hold) continue; ma = 0; mb = 1; } else if (b.wallHit && !a.wallHit) { if (a.hold) continue; mb = 0; ma = 1; } else if (a.wallHit && b.wallHit && ma + mb > 0) { // both held by walls: separate along the free (wall-tangent) axis only
              const e = 0.08, g = this.grid, wx = g.wdAt(a.x + e, a.y) - g.wdAt(a.x - e, a.y), wy = g.wdAt(a.x, a.y + e) - g.wdAt(a.x, a.y - e), wl = Math.hypot(wx, wy); if (wl < 1e-9) continue;
              let tx = -wy / wl, ty = wx / wl, al = dx * tx + dy * ty; if (al < 0) { tx = -tx; ty = -ty; al = -al; } const pr = dx * ty - dy * tx, need = Math.sqrt(Math.max(0, R * R - pr * pr)) - al; if (need <= 0) continue;
              const sa = need * ma / (ma + mb), sb = need * mb / (ma + mb); a.x -= tx * sa; a.y -= ty * sa; b.x += tx * sb; b.y += ty * sb; continue; } else continue; }
          if (ma + mb <= 0) { if (!friends && !a.hold && !b.hold) { ma = mb = 1; } else continue; }
          const sa = pen * ma / (ma + mb), sb = pen * mb / (ma + mb);
          this.shove(a, -nx * sa, -ny * sa, ta, both); this.shove(b, nx * sb, ny * sb, tb, both);
        }
      }
    }
    clamp() {
      for (const u of this.units) { if (u.dead || u.hold) continue; // terrain always wins
        for (let k = 0; k < 2; k++) { const w = this.grid.wdAt(u.x, u.y); if (w >= u.type.r) break; const e = 0.08, gx = this.grid.wdAt(u.x + e, u.y) - this.grid.wdAt(u.x - e, u.y), gy = this.grid.wdAt(u.x, u.y + e) - this.grid.wdAt(u.x, u.y - e), gl = Math.hypot(gx, gy); if (gl < 1e-9) break; u.x += gx / gl * (u.type.r - w); u.y += gy / gl * (u.type.r - w); u.wallHit = true; } }
    }
    shove(u, dx, dy, tangential, free) {
      if (tangential) { // anchored attacker: rotate about its target (range is preserved exactly); pushes from non-anchored friends are capped
        const T = u.target; if (!T || T.dead) return; const rx = u.x - T.x, ry = u.y - T.y, rl = Math.hypot(rx, ry) || 1, tx = -ry / rl, ty = rx / rl;
        let k = (dx * tx + dy * ty) * (free ? 1.5 : 1); if (!free) k = Math.max(-0.04, Math.min(0.04, k)); const ex = rx + tx * k, ey = ry + ty * k, el = Math.hypot(ex, ey) || 1; u.x = T.x + ex / el * rl; u.y = T.y + ey / el * rl; return;
      }
      u.x += dx; u.y += dy;
    }
    step() {
      this.tick++; this.rebuild(); if (P.mfield) this.meleeFields();
      for (const s of this.structs) for (const p of [0, 1]) if (!s.seen[p]) for (const u of this.units) if (u.player === p && !u.dead) { const dx = Math.max(s.x0 - u.x, 0, u.x - s.x1), dy = Math.max(s.y0 - u.y, 0, u.y - s.y1); if (dx * dx + dy * dy < this.sight * this.sight) { s.seen[p] = 1; this.beliefs[p].rebuild(this, p); this.log.push([this.tick, 'reveal', p]); break; } }
      if (this.coarse) this.coarse.tick();
      const us = this.units;
      for (const u of us) if (!u.dead) { u.px = u.x; u.py = u.y; u.wallHit = false; u.pm = u.mode; }
      for (const u of us) if (!u.dead) this.think(u);
      for (const u of us) if (!u.dead) this.steer(u);
      for (const u of us) { if (u.dead) continue; let dvx = u.nvx - u.vx, dvy = u.nvy - u.vy; const dl = Math.hypot(dvx, dvy), mx = u.type.accel * DT; if (dl > mx) { dvx *= mx / dl; dvy *= mx / dl; } u.vx += dvx; u.vy += dvy; u.x += u.vx * DT; u.y += u.vy * DT; }
      this.contacts();
      for (const u of us) { if (u.dead) continue;
        if (u.hold) { u.x = u.px; u.y = u.py; }
        u.x = q(u.x); u.y = q(u.y); const ax = (u.x - u.px) / DT, ay = (u.y - u.py) / DT, sp = Math.hypot(ax, ay), ps = Math.hypot(u.ax, u.ay);
        if (sp > 0.5 && ps > 0.5 && ax * u.ax + ay * u.ay < 0) u.m.rev++;
        if (u.wallHit && u.mode === 'move') u.m.wall++;
        if (u.mode !== 'move') u.m.still += sp * DT; u.m.travel += sp * DT;
        if (u.mode === 'move' && sp < 0.25 * u.want) { u.blocked++; u.m.stuck++; } else if (u.blocked > 0) u.blocked -= 2;
        if (u.mode === 'attack' && u.target && Math.hypot(u.x - u.target.x, u.y - u.target.y) > u.target.type.r + u.type.r + u.type.range + 0.12) u.m.pushedOut++;
        u.ax = ax; u.ay = ay; u.vx = q(u.vx); u.vy = q(u.vy);
      }
    }
  }
  const api = { Sim, Grid, TYPES, P, DT, CS };
  if (typeof module !== 'undefined' && module.exports) module.exports = api; else root.MoveSim = api;
})(typeof window !== 'undefined' ? window : globalThis);
