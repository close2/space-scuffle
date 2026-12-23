// Two alternatives to the clean-room ground movement, on the motion-look scenes. Not authoritative; see README.md.
//   steer 'orca': every unit, idle ones too, picks its velocity in velocity space with reciprocity (ORCA, van den Berg et al. 2011).
//   steer 'push': units walk straight at their place; only fixed bodies are avoided (the same velocity solve, fixed bodies only);
//                 friends are parted by contact projection, idle ones are pushed and spring back (the StarCraft II way).
//   places true : every unit that will stand gets a distinct place when the order is given (move spots, firing rows, waiting rows).
//   places false: everybody aims at the goal point or the target itself.
// Floating point, state snapped to 1/4096 each tick, all loops in id order: repeat runs are identical on one machine.
'use strict';
const { KIND } = require('./scenes.js');
const DT = 0.04;
const P = { // every tunable of the prototype; ablations in README.md
  horizon: 1.0,        // s, ORCA look-ahead against units
  horizonFixed: 0.5,   // s, against fixed bodies
  near: 4.0,           // world units, neighbours looked at
  maxNear: 10,         // neighbours used, nearest first
  idleShare: 0.8,      // share of the avoidance an idle unit takes against a unit under orders
  gap: 0.1,            // world units between two places
  movingOverlap: 0.12, // share of the radius sum two walking friends may overlap in contact
  idleReturn: 0.5,     // share of its speed an idle unit uses to go back to its place
  orcaRadius: 0.9,     // share of the body radius the velocity solve keeps clear; contact holds the rest
  truncate: true,      // look no further ahead than the unit's own arrival
  exchange: true,      // idle units off their places trade places
  goHome: true,        // an idle unit that made way walks back to a place of the block
  chain: 3,            // how many idle units deep a block makes way for one unit under orders
  skew: 0.02,          // rad, turn of the wished velocity to the right: breaks the head-on tie
};
const snap = (v) => Math.round(v * 4096) / 4096;
const det = (ax, ay, bx, by) => ax * by - ay * bx;

function makeWorld(sc, opt) {
  const units = sc.units.map((u, id) => ({
    id, slug: u.slug, owner: u.owner, g: u.g, ...KIND[u.slug], x: u.x, y: u.y, vx: 0, vy: 0, ox: 0, oy: 0, deg: 0,
    order: null, place: null, firing: false, anchored: false, fixed: u.slug === 'wall', home: { x: u.x, y: u.y }, stall: 0,
    pushed: 0, yields: 0, yielded: 0,
  }));
  return { units, sc, tick: 0, opt: { ...P, ...opt }, lineOps: 0 };
}

// ---- places ------------------------------------------------------------------------------------------------------
function freeOf(w, x, y, pitch, group) { // no other unit stands on, or is going to, this place
  for (const o of w.units) {
    if (group.has(o.id) || o.fixed) continue;
    const q = o.place || (o.order ? null : o.home); if (!q) continue;
    if (Math.hypot(q.x - x, q.y - y) < Math.max(pitch, o.r + pitch / 2) * 0.9) return false;
  }
  return true;
}
function match(units, spots, cost) { // smallest pair first, ties by id and index
  const pairs = [];
  for (const u of units) spots.forEach((s, k) => pairs.push([cost(u, s), u.id, k, u, s]));
  pairs.sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
  const used = new Set();
  for (const [, , k, u, s] of pairs) if (!u.place && !used.has(k)) { u.place = s; used.add(k); }
}
function moveSpots(w, group, gx, gy) { // hexagonal lattice fixed to the goal point, nearest free points first
  const pitch = 2 * Math.max(...group.map((u) => u.r)) + w.opt.gap, ids = new Set(group.map((u) => u.id)), cand = [];
  const n = Math.ceil(Math.sqrt(group.length + w.units.length)) + 3;
  for (let a = -n; a <= n; a++) for (let b = -n; b <= n; b++) {
    const x = gx + (a + b / 2) * pitch, y = gy + b * pitch * 0.8660254;
    cand.push({ x, y, d: Math.hypot(x - gx, y - gy) });
  }
  cand.sort((p, q) => p.d - q.d || p.x - q.x || p.y - q.y);
  const spots = [];
  for (const c of cand) { if (freeOf(w, c.x, c.y, pitch, ids)) spots.push({ x: c.x, y: c.y, fire: false }); if (spots.length === group.length) break; }
  // keep the group's shape: each unit takes the place that lies in the crowd of places as it lies in the group
  const mid = (a) => [a.reduce((t, q) => t + q.x, 0) / a.length, a.reduce((t, q) => t + q.y, 0) / a.length];
  const [ux, uy] = mid(group), [sx, sy] = mid(spots);
  match(group, spots, (u, s) => Math.hypot((u.x - ux) - (s.x - sx), (u.y - uy) - (s.y - sy)));
}
function ringPlaces(w, group, t) { // firing rows from the longest reach inwards, then waiting rows outwards
  const r = Math.max(...group.map((u) => u.r)), range = Math.min(...group.map((u) => u.range)), pitch = 2 * r + w.opt.gap;
  const cx = group.reduce((a, u) => a + u.x, 0) / group.length, cy = group.reduce((a, u) => a + u.y, 0) / group.length;
  const face = Math.atan2(cy - t.y, cx - t.x), touch = t.r + r, spots = [];
  const row = (rho, fire, k) => {
    const n = Math.floor(2 * Math.PI * rho / pitch);
    for (let i = 0; i < n; i++) {
      const off = ((i + (k % 2) / 2) / n) * 2 * Math.PI, a = face + off;
      const x = t.x + rho * Math.cos(a), y = t.y + rho * Math.sin(a);
      if (group.some(() => true) && !w.units.some((o) => o.fixed && Math.hypot(o.x - x, o.y - y) < o.r + r))
        spots.push({ x, y, fire, rank: (fire ? 0 : 100) + Math.min(off, 2 * Math.PI - off) + (fire ? -k : k) * 0.01 });
    }
  };
  let k = 0;
  for (let rho = touch + Math.max(range - 0.1, 0.02); rho >= touch + 0.01; rho -= pitch) row(rho, true, k++);
  for (let q = 1; spots.length < group.length + 3 * k + 40 && q < 12; q++) row(touch + Math.max(range - 0.1, 0.02) + q * pitch, false, q);
  spots.sort((a, b) => a.rank - b.rank);            // firing places nearest the side the group comes from first
  const fire = spots.filter((s) => s.fire).slice(0, group.length);
  const wait = spots.filter((s) => !s.fire).slice(0, Math.max(0, group.length - fire.length));
  match(group, fire.concat(wait), (u, s) => Math.hypot(u.x - s.x, u.y - s.y) + (s.fire ? 0 : 1000));
}
function giveOrder(w, who, o) {
  const group = who.map((i) => w.units[i]);
  for (const u of group) { u.order = o; u.place = null; u.firing = false; u.anchored = false; u.stall = 0; u.home = null; }
  if (o.k === 'hold') { for (const u of group) u.anchored = true; return; }
  if (!w.opt.places) return;
  if (o.k === 'move') moveSpots(w, group, o.x, o.y); else ringPlaces(w, group, w.units[o.target]);
}

// ---- wished velocity -----------------------------------------------------------------------------------------------
function towards(u, x, y, speed) {
  const dx = x - u.x, dy = y - u.y, d = Math.hypot(dx, dy), step = speed * DT;
  if (d < 1e-9) return [0, 0];
  const s = d <= step ? d / DT : speed;
  return [dx / d * s, dy / d * s];
}
function wish(w, u) {
  if (u.fixed || u.anchored) return [0, 0];
  if (!u.order) { // idle: back to its place
    if (!w.opt.goHome) { if (!u.yielded) u.home = { x: u.x, y: u.y }; return [0, 0]; }
    const d = Math.hypot(u.home.x - u.x, u.home.y - u.y);
    return d < 0.01 ? [0, 0] : towards(u, u.home.x, u.home.y, u.speed * w.opt.idleReturn);
  }
  const o = u.order;
  if (u.place) return towards(u, u.place.x, u.place.y, u.speed);
  if (o.k === 'move') return towards(u, o.x, o.y, u.speed);
  const t = w.units[o.target]; return towards(u, t.x, t.y, u.speed);
}
function settle(w, u) { // after the step: has the unit arrived?
  if (!u.order || u.anchored) return;
  const o = u.order, moved = Math.hypot(u.vx, u.vy) * DT;
  u.stall = moved < 0.25 * u.speed * DT ? u.stall + 1 : 0;
  if (u.place) {
    if (Math.hypot(u.place.x - u.x, u.place.y - u.y) < 0.02) {
      if (o.k === 'move') { u.order = null; u.home = { x: u.place.x, y: u.place.y }; u.place = null; } else if (u.place.fire) u.anchored = true;
    }
    return;
  }
  if (o.k === 'move') { // no places: at the point, or held up near it by friends that are there already
    const d = Math.hypot(o.x - u.x, o.y - u.y);
    if (d < 0.05 || (u.stall >= 12 && d < 6)) { u.order = null; u.home = { x: u.x, y: u.y }; }
  } else {
    const t = w.units[o.target];
    if (Math.hypot(t.x - u.x, t.y - u.y) <= t.r + u.r + u.range) u.anchored = true;
  }
}

// ---- velocity solve (ORCA; the linear programs follow the RVO2 library) ----------------------------------------------------
const still = (u) => u.fixed || u.anchored;
const resting = (u) => !u.order && !u.fixed && Math.hypot(u.home.x - u.x, u.home.y - u.y) < 0.01;
function share(w, a, b) { // part of the avoidance a takes against b; 0 = a does not react to b
  if (still(b) || a.owner !== b.owner) return 1;
  const ia = !a.order, ib = !b.order;
  if (ia && ib) return b.yielded && b.yielded < w.opt.chain && !(a.yielded && a.yielded <= b.yielded) ? 1 : resting(a) ? 0 : resting(b) ? 1 : 0.5;
  if (ia) return w.opt.idleShare; if (ib) return 1 - w.opt.idleShare;
  return 0.5;
}
function lp1(L, i, rad, ox, oy, dirOpt, res) {
  const l = L[i], dp = l.px * l.dx + l.py * l.dy, disc = dp * dp + rad * rad - (l.px * l.px + l.py * l.py);
  if (disc < 0) return false;
  const sq = Math.sqrt(disc); let tl = -dp - sq, tr = -dp + sq;
  for (let j = 0; j < i; j++) {
    const m = L[j], den = det(l.dx, l.dy, m.dx, m.dy), num = det(m.dx, m.dy, l.px - m.px, l.py - m.py);
    if (Math.abs(den) <= 1e-9) { if (num < 0) return false; continue; }
    const t = num / den;
    if (den >= 0) tr = Math.min(tr, t); else tl = Math.max(tl, t);
    if (tl > tr) return false;
  }
  let t;
  if (dirOpt) t = ox * l.dx + oy * l.dy > 0 ? tr : tl;
  else t = Math.min(tr, Math.max(tl, l.dx * (ox - l.px) + l.dy * (oy - l.py)));
  res[0] = l.px + t * l.dx; res[1] = l.py + t * l.dy; return true;
}
function lp2(L, rad, ox, oy, dirOpt, res) {
  const n = Math.hypot(ox, oy);
  if (dirOpt) { res[0] = ox * rad; res[1] = oy * rad; } else if (n > rad) { res[0] = ox / n * rad; res[1] = oy / n * rad; } else { res[0] = ox; res[1] = oy; }
  for (let i = 0; i < L.length; i++) {
    if (det(L[i].dx, L[i].dy, L[i].px - res[0], L[i].py - res[1]) > 0) {
      const tx = res[0], ty = res[1];
      if (!lp1(L, i, rad, ox, oy, dirOpt, res)) { res[0] = tx; res[1] = ty; return i; }
    }
  }
  return L.length;
}
function lp3(L, nFixed, begin, rad, res) {
  let dist = 0;
  for (let i = begin; i < L.length; i++) {
    if (det(L[i].dx, L[i].dy, L[i].px - res[0], L[i].py - res[1]) <= dist) continue;
    const proj = L.slice(0, nFixed);
    for (let j = nFixed; j < i; j++) {
      const d = det(L[i].dx, L[i].dy, L[j].dx, L[j].dy); let px, py;
      if (Math.abs(d) <= 1e-9) {
        if (L[i].dx * L[j].dx + L[i].dy * L[j].dy > 0) continue;
        px = (L[i].px + L[j].px) / 2; py = (L[i].py + L[j].py) / 2;
      } else {
        const t = det(L[j].dx, L[j].dy, L[i].px - L[j].px, L[i].py - L[j].py) / d;
        px = L[i].px + t * L[i].dx; py = L[i].py + t * L[i].dy;
      }
      let dx = L[j].dx - L[i].dx, dy = L[j].dy - L[i].dy; const n = Math.hypot(dx, dy) || 1;
      proj.push({ px, py, dx: dx / n, dy: dy / n });
    }
    const tx = res[0], ty = res[1];
    if (lp2(proj, rad, -L[i].dy, L[i].dx, true, res) < proj.length) { res[0] = tx; res[1] = ty; }
    dist = det(L[i].dx, L[i].dy, L[i].px - res[0], L[i].py - res[1]);
  }
}
function orcaLine(a, b, sh, tau, k) {
  const rx = b.x - a.x, ry = b.y - a.y, bvx = still(b) ? 0 : b.vx, bvy = still(b) ? 0 : b.vy;
  const vx = a.vx - bvx, vy = a.vy - bvy, d2 = rx * rx + ry * ry, cr = (a.r + b.r) * k, cr2 = cr * cr;
  let dx, dy, ux, uy;
  if (d2 > cr2) {
    const it = 1 / tau, wx = vx - it * rx, wy = vy - it * ry, wl2 = wx * wx + wy * wy, d1 = wx * rx + wy * ry;
    if (d1 < 0 && d1 * d1 > cr2 * wl2) {
      const wl = Math.sqrt(wl2) || 1e-9, nx = wx / wl, ny = wy / wl; dx = ny; dy = -nx; ux = (cr * it - wl) * nx; uy = (cr * it - wl) * ny;
    } else {
      const leg = Math.sqrt(d2 - cr2);
      if (det(rx, ry, wx, wy) > 0) { dx = (rx * leg - ry * cr) / d2; dy = (rx * cr + ry * leg) / d2; } else { dx = -(rx * leg + ry * cr) / d2; dy = -(-rx * cr + ry * leg) / d2; }
      const d2v = vx * dx + vy * dy; ux = d2v * dx - vx; uy = d2v * dy - vy;
    }
  } else {
    const it = 1 / DT, wx = vx - it * rx, wy = vy - it * ry, wl = Math.hypot(wx, wy) || 1e-9, nx = wx / wl, ny = wy / wl;
    dx = ny; dy = -nx; ux = (cr * it - wl) * nx; uy = (cr * it - wl) * ny;
  }
  return { px: a.vx + sh * ux, py: a.vy + sh * uy, dx, dy };
}
function reach(w, u) { // seconds until the unit is at its place: nothing later than that is its concern
  const q = u.place || (u.order ? (u.order.k === 'move' ? u.order : w.units[u.order.target]) : u.home);
  const sp = u.order ? u.speed : u.speed * w.opt.idleReturn;
  return Math.max(2 * DT, Math.hypot(q.x - u.x, q.y - u.y) / sp);
}
function exchangeHomes(w) { // places belong to the block, not to a unit: two idle friends off their places trade
  const off = w.units.filter((u) => !u.order && !u.fixed && !resting(u)); // them when the farther of the two walks gets shorter
  const far = (u, h) => Math.hypot(h.x - u.x, h.y - u.y);
  for (const a of off) for (const b of off) {
    if (b.id <= a.id || a.owner !== b.owner) continue;
    if (Math.max(far(a, b.home), far(b, a.home)) < Math.max(far(a, a.home), far(b, b.home)) - 0.05) { const h = a.home; a.home = b.home; b.home = h; }
  }
  // a place shut in by resting friends moves out to its owner: the friend in between takes it and gives up its own
  for (const d of w.units) {
    if (d.order || d.fixed || resting(d) || d.yielded) continue;
    const far = Math.hypot(d.home.x - d.x, d.home.y - d.y); let best = null, bd = far - 0.05;
    for (const r of w.units) {
      if (r === d || r.owner !== d.owner || r.order || r.fixed || !resting(r)) continue;
      const mine = Math.hypot(r.home.x - d.x, r.home.y - d.y), its = Math.hypot(d.home.x - r.x, d.home.y - r.y);
      if (mine < bd && Math.max(mine, its) < far - 0.05 && its < 2 * (r.r + d.r)) { bd = mine; best = r; }
    }
    if (best) { const h = d.home; d.home = best.home; best.home = h; }
  }
}
function solve(w, u, near, wx, wy) {
  const own = w.opt.truncate ? reach(w, u) : 1e9;
  const fixedL = [], softL = []; let pressed = 99;
  const theirs = (b) => (w.opt.truncate && b.order && !still(b) ? reach(w, b) : 1e9); // nor anything after the other's arrival
  for (const b of near) {
    const hard = still(b) || b.owner !== u.owner;
    if (!hard && w.opt.steer === 'push') continue;
    const sh = share(w, u, b); if (sh === 0) continue;
    (hard ? fixedL : softL).push(orcaLine(u, b, sh, Math.min(u.order || (!b.order && !b.yielded) ? own : 1e9, theirs(b), hard ? w.opt.horizonFixed : w.opt.horizon), w.opt.orcaRadius));
    if (!hard) { const lv = b.order ? 1 : b.yielded ? b.yielded + 1 : 99; if (lv < pressed) pressed = lv; }
  }
  const L = fixedL.concat(softL); w.lineOps += L.length;
  if (L.length === 0) return [wx, wy];
  const res = [0, 0], fail = lp2(L, u.speed, wx, wy, false, res);
  if (fail < L.length) lp3(L, fixedL.length, fail, u.speed, res);
  if (!u.order && pressed <= w.opt.chain && Math.hypot(res[0] - wx, res[1] - wy) > 0.05) u.yields = u.yields ? Math.min(u.yields, pressed) : pressed; // makes way: one tick, not remembered
  return res;
}

// ---- one tick --------------------------------------------------------------------------------------------------------
function neighbours(w) { // uniform grid, cell = look distance; lists in id order
  const cell = w.opt.near + 2, grid = new Map(), key = (cx, cy) => cx * 4096 + cy;
  for (const u of w.units) { const k = key(Math.floor(u.x / cell), Math.floor(u.y / cell)); if (!grid.has(k)) grid.set(k, []); grid.get(k).push(u); }
  return (u, reach) => {
    const out = [], cx = Math.floor(u.x / cell), cy = Math.floor(u.y / cell);
    for (let a = -1; a <= 1; a++) for (let b = -1; b <= 1; b++) for (const o of grid.get(key(cx + a, cy + b)) || []) {
      if (o === u) continue; const d = Math.hypot(o.x - u.x, o.y - u.y) - o.r - u.r; if (d < reach) out.push([d, o]);
    }
    out.sort((p, q) => p[0] - q[0] || p[1].id - q[1].id); return out;
  };
}
function contact(w, find) {
  for (let pass = 0; pass < 3; pass++) for (const a of w.units) {
    if (a.fixed) continue;
    for (const [, b] of find(a, 0)) {
      if (b.id < a.id && !b.fixed) continue;
      const friends = a.owner === b.owner, bothWalk = friends && a.order && b.order && !still(a) && !still(b);
      const need = (a.r + b.r) * (bothWalk ? 1 - w.opt.movingOverlap : 1);
      let dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy); if (d >= need) continue;
      if (d < 1e-6) { dx = 1; dy = 0; d = 1; }
      let ma, mb; // mobility
      if (!friends) { ma = still(a) || !a.order ? 0 : 1; mb = still(b) || !b.order ? 0 : 1; } else {
        ma = still(a) ? 0 : !a.order ? (resting(a) && !b.order && !(b.yielded && b.yielded < w.opt.chain) ? 0 : 1) : (b.order ? 1 : 0.25);
        mb = still(b) ? 0 : !b.order ? (resting(b) && !a.order && !(a.yielded && a.yielded < w.opt.chain) ? 0 : 1) : (a.order ? 1 : 0.25);
      }
      if (ma + mb === 0) continue;
      const push = (need - d) / (ma + mb), nx = dx / d, ny = dy / d;
      a.x -= nx * push * ma; a.y -= ny * push * ma; b.x += nx * push * mb; b.y += ny * push * mb;
      const lv = (p) => (p.order ? 1 : p.yielded ? p.yielded + 1 : 99);
      if (friends && !a.order && ma && lv(b) <= w.opt.chain) a.yields = a.yields ? Math.min(a.yields, lv(b)) : lv(b);
      if (friends && !b.order && mb && lv(a) <= w.opt.chain) b.yields = b.yields ? Math.min(b.yields, lv(a)) : lv(a);
    }
  }
}
function step(w) {
  w.tick++;
  for (const o of w.sc.orders) if (o.t === w.tick) giveOrder(w, o.who, o.o);
  if (w.opt.exchange) exchangeHomes(w);
  const find = neighbours(w), next = [];
  for (const u of w.units) { u.yielded = u.yields; u.yields = 0; }
  for (const u of w.units) { // decide from the state of the tick before: order independent
    let [wx, wy] = wish(w, u);
    if (still(u)) { next.push([0, 0]); continue; }
    if (wx || wy) { const c = Math.cos(w.opt.skew), s = Math.sin(w.opt.skew); [wx, wy] = [wx * c - wy * s, wx * s + wy * c]; }
    const near = find(u, w.opt.near).slice(0, w.opt.maxNear).map((p) => p[1]);
    next.push(solve(w, u, near, wx, wy));
  }
  const before = w.units.map((u) => [u.x, u.y]);
  w.units.forEach((u, i) => { u.ox = next[i][0]; u.oy = next[i][1]; u.x += u.ox * DT; u.y += u.oy * DT; });
  contact(w, find);
  w.units.forEach((u, i) => {
    u.x = snap(u.x); u.y = snap(u.y); u.vx = (u.x - before[i][0]) / DT; u.vy = (u.y - before[i][1]) / DT;
    u.pushed += Math.hypot(u.vx - u.ox, u.vy - u.oy) * DT;
    if (Math.hypot(u.ox, u.oy) > 0.2) u.deg = Math.atan2(u.oy, u.ox) * 180 / Math.PI;
    settle(w, u);
  });
}
module.exports = { makeWorld, step, P, DT };
