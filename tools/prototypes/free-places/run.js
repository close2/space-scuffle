'use strict';
// node run.js [runs] [scene,scene...] ['<options json>']   the scenes with the places as shipped ("in") and with free places ("free")
// node run.js cost                                          the time of one order for 400 units
// node run.js show <scene> [variant]                        a character picture of the end of one run
const { Sim, TR } = require('../movement/sim.js');
const { pick, held } = require('./places.js');

// The movement prototype with one change: a travel order whose places friends already hold gets free places.
class FreeSim extends Sim {
  constructor(W, H, free, opt) { super(W, H); this.free = free; this.opt = opt || {}; }
  holders(us) { // the place every friend outside the group holds
    const mine = new Set(us), out = [];
    for (const o of this.units) {
      if (o.dead || mine.has(o) || o.player !== us[0].player) continue;
      const k = o.order.kind;
      if (k === 'idle') out.push({ x: o.x, y: o.y, r: o.type.r });
      else if ((k === 'move' || k === 'amove') && !o.order.open) out.push({ x: o.order.x, y: o.order.y, r: o.type.r });
    }
    return out;
  }
  order(us, o) {
    super.order(us, o);
    if (this.free && (o.kind === 'move' || o.kind === 'amove')) for (const u of us) u.order.open = true; // its place is not final yet
  }
  // A group's places become final when its first unit comes within `near` of the commanded point: from what rests there then.
  step() {
    const near = this.opt.near === undefined ? 10 : this.opt.near, due = new Map();
    for (const u of this.units) {
      if (u.dead || !u.order.open) continue;
      if (!due.has(u.order.gid)) due.set(u.order.gid, { us: [], now: false });
      const g = due.get(u.order.gid); g.us.push(u);
      if (this.opt.atOrder || Math.hypot(u.x - u.order.gx, u.y - u.order.gy) < near) g.now = true;
    }
    for (const { us, now } of due.values()) if (now) this.settle(us);
    super.step();
  }
  settle(us) {
    const o = { x: us[0].order.gx, y: us[0].order.gy }, holders = this.holders(us);
    for (const u of us) u.order.open = false;
    if (!us.some((u) => held(u.order.x, u.order.y, u.type.r, holders, this.opt.fit))) return;
    const places = pick(us.map((u) => ({ id: u.id, x: u.x, y: u.y, r: u.type.r, tr: TR(u.type) })), o, holders, this.grid, this.opt);
    if (places) us.forEach((u, k) => { u.order.x = places[k].x; u.order.y = places[k].y; u.order.spot = true; u.inShadow = places[k].inShadow; });
  }
}

function rng(seed) { let a = seed >>> 0; return () => { a |= 0; a = a + 0x6D2B79F5 | 0; let t = Math.imul(a ^ a >>> 15, 1 | a); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296 * 2 - 1; }; }
// A scene: { sim, residents, movers, at: [[tick, units, order]], point, ticks }. Variant 0 is exact, the others are jittered.
function scene(name, variant, free, opt) {
  const R = rng(variant * 7919 + 77), on = variant > 0 ? 1 : 0, j = 0.04 * on, dy = 1.2 * on * R();
  const sim = new FreeSim(88, 64, free, opt); sim.grid.border();
  const sc = { sim, residents: [], movers: [], at: [], point: null, ticks: 500 };
  const block = (c, n, cx, cy, type = 'rifle', gap = 0.1) => {
    const out = [], p = 2 * 0.375 + gap;
    for (let a = 0; a < c; a++) for (let b = 0; b < n; b++) out.push([type, cx + (a - (c - 1) / 2) * p + R() * j, cy + (b - (n - 1) / 2) * p + R() * j]);
    return out;
  };
  const walls = []; let res = [], groups = [];
  const go = (tick, g, x, y) => { sc.at.push([tick, g, { kind: 'move', x, y }]); };
  switch (name) {
    case 'stop': res = block(6, 6, 44, 32); groups = [block(2, 4, 32, 32 + dy)]; sc.point = [44, 32]; break;
    case 'small25': res = block(5, 5, 44, 32); groups = [block(2, 4, 31, 32 + dy)]; sc.point = [60, 32 - dy]; sc.ticks = 480; break;
    case 'twoturn': res = block(6, 6, 44, 32); groups = [block(2, 4, 32, 32 + dy), block(4, 2, 44, 20)]; sc.point = [60, 32]; sc.second = [70, 44, 46]; sc.ticks = 560; break;
    case 'rally': for (let k = 0; k < 20; k++) groups.push([['rifle', 33 + (k % 5) + R() * j, 20 + Math.floor(k / 5) + R() * j]]); sc.point = [22, 30 + dy]; sc.ticks = 800; break;
    case 'narrow': // the point lies in a corridor three bodies wide, and a crowd stands on it
      walls.push([36, 0, 52, 30.8], [36, 33.2, 52, 64]); res = block(4, 3, 44, 32, 'rifle', 0.02); groups = [block(2, 4, 26, 32 + dy)]; sc.point = [44, 32]; break;
    case 'wall': // the point lies against a wall, the crowd between the wall and the group
      walls.push([46, 20, 48, 44]); res = block(3, 6, 44.6, 32); groups = [block(2, 4, 30, 32 + dy)]; sc.point = [45.4, 32]; break;
    case 'twogroups': // two groups are sent to one free point, the second 50 ticks after the first
      groups = [block(3, 4, 30, 32 + dy), block(3, 4, 44, 16)]; sc.point = [44, 32]; sc.second = [60, 44, 32]; break;
    case 'leaves': // the crowd on the point is sent away while the group is on its way
      res = block(6, 6, 44, 32); groups = [block(2, 4, 26, 32 + dy)]; sc.point = [44, 32]; sc.leave = [60, 44, 50]; break;
    case 'gap': { // a free gap on the point, walled in by a ring of friends two deep
      for (const q of block(8, 8, 44, 32)) if (Math.hypot(q[1] - 44, q[2] - 32) > 1.3) res.push(q);
      groups = [block(1, 3, 30, 32 + dy)]; sc.point = [44, 32]; break; }
    default: throw new Error('no scene ' + name);
  }
  for (const w of walls) sim.grid.rect(...w);
  sim.ready();
  sc.residents = res.map((q) => sim.add(...[q[0], 0, q[1], q[2]]));
  const gs = groups.map((g) => g.map((q) => sim.add(q[0], 0, q[1], q[2])));
  sc.movers = gs.flat();
  if (name === 'rally') gs.forEach((g, k) => go(10 + 25 * k, g, ...sc.point));
  else { go(10, gs[0], ...sc.point); if (sc.second) go(sc.second[0], gs[1], sc.second[1], sc.second[2]); }
  if (sc.leave) go(sc.leave[0], sc.residents, sc.leave[1], sc.leave[2]);
  for (const u of sim.units) { u.x0 = u.x; u.y0 = u.y; }
  return sc;
}

function run(name, variant, free, opt) {
  const sc = scene(name, variant, free, opt), sim = sc.sim, all = sim.units;
  let arrive = 0, rest = 0, walked = 0;
  for (let t = 0; t < sc.ticks; t++) {
    for (const [tick, g, o] of sc.at) if (tick === t) sim.order(g, o);
    const was = all.map((u) => [u.x, u.y, u.order.kind]);
    sim.step();
    all.forEach((u, k) => {
      const d = Math.hypot(u.x - was[k][0], u.y - was[k][1]);
      if (sc.movers.includes(u) && was[k][2] !== 'idle' && u.order.kind === 'idle') arrive = t;
      if (d > 0.01 / 25 * 25 * 0.04) rest = t; // moved more than 0.01 a second ago: the measure of rest.py is 0.01 a tick
      if (sc.residents.includes(u) && !sc.leave) walked += d;
    });
  }
  if (sc.movers.some((u) => u.order.kind !== 'idle')) arrive = sc.ticks;
  const moved = sc.leave ? [0] : sc.residents.map((u) => Math.hypot(u.x - u.x0, u.y - u.y0));
  const last = sc.second && name !== 'twogroups' ? [sc.second[1], sc.second[2]] : sc.point;
  const who = name === 'twoturn' ? sc.movers.slice(8) : sc.movers;
  const off = who.map((u) => Math.hypot(u.x - last[0], u.y - last[1])).sort((a, b) => a - b);
  let overlap = 0;
  for (const a of all) for (const b of all) if (a.id < b.id) overlap = Math.max(overlap, (a.type.r + b.type.r - Math.hypot(a.x - b.x, a.y - b.y)) / (a.type.r + b.type.r));
  return { arrive, rest: Math.max(0, rest - arrive), moved: Math.max(0, ...moved), walked, far: off[off.length - 1], mid: off[off.length >> 1], overlap, inShadow: sc.movers.filter((u) => u.inShadow).length, sc };
}

const SCENES = ['stop', 'rally', 'small25', 'twoturn', 'narrow', 'wall', 'twogroups', 'leaves', 'gap'];
const median = (a) => { const s = a.slice().sort((x, y) => x - y); return (s[(s.length - 1) >> 1] + s[s.length >> 1]) / 2; };
function table(runs, names, opt) {
  console.log('scene      places  last arrival  rest after  resident moved  residents walked  farthest from point  median  overlap');
  for (const name of names) for (const free of [false, true]) {
    const r = []; for (let v = 0; v < runs; v++) r.push(run(name, v, free, opt));
    const col = (k, d = 1) => (median(r.map((x) => x[k])).toFixed(d) + '/' + Math.max(...r.map((x) => x[k])).toFixed(d)).padStart(12);
    console.log(name.padEnd(10), free ? 'free ' : 'in   ', col('arrive', 0), col('rest', 0), col('moved', 2), col('walked'), col('far', 2), col('mid', 2), col('overlap', 2), free && r.some((x) => x.inShadow) ? ' places in a shadow given' : '');
  }
}
function show(name, variant) {
  for (const free of [false, true]) {
    const { sc } = run(name, variant, free), g = sc.sim.grid, x0 = 14, x1 = 66, y0 = 14, y1 = 50, rows = [];
    for (let y = y0; y < y1; y += 0.5) { let s = ''; for (let x = x0; x < x1; x += 0.5) s += g.wdAt(x + 0.25, y + 0.25) < 0 ? '#' : ' '; rows.push(s.split('')); }
    const put = (u, c) => { const r = Math.floor((u.y - y0) / 0.5), k = Math.floor((u.x - x0) / 0.5); if (rows[r] && rows[r][k] !== undefined) rows[r][k] = c; };
    for (const u of sc.residents) put(u, 'o'); for (const u of sc.movers) put(u, 'X');
    put({ x: sc.point[0], y: sc.point[1] }, '+');
    console.log(free ? 'free places' : 'walks in'); console.log(rows.map((r) => r.join('').replace(/\s+$/, '')).filter((r, k, a) => r || (a[k - 1] && a[k - 1].length)).join('\n'));
  }
}
function cost() { // one order: 100 units sent onto 300 that rest, and 400 sent onto no one
  for (const [n, m] of [[100, 300], [8, 392], [1, 399], [400, 0]]) {
    const sim = new FreeSim(160, 160, true); sim.grid.border(); sim.ready();
    const side = Math.ceil(Math.sqrt(m)), res = [], us = [];
    for (let k = 0; k < m; k++) res.push(sim.add('rifle', 0, 80 + (k % side - side / 2) * 0.85, 80 + (Math.floor(k / side) - side / 2) * 0.85));
    for (let k = 0; k < n; k++) us.push(sim.add('rifle', 0, 20 + (k % 20) * 0.85, 70 + Math.floor(k / 20) * 0.85));
    const plain = new FreeSim(160, 160, false); plain.grid.border(); plain.ready();
    const pu = []; for (const u of sim.units) { const c = plain.add('rifle', 0, u.x, u.y); if (us.includes(u)) pu.push(c); }
    const time = (f) => { const t = process.hrtime.bigint(); f(); return Number(process.hrtime.bigint() - t) / 1e6; };
    const a = time(() => plain.order(pu, { kind: 'move', x: 80, y: 80 }));
    sim.order(us, { kind: 'move', x: 80, y: 80 }); const places = us.map((u) => [u.order.x, u.order.y]); let b = 0;
    for (let k = 0; k < 20; k++) { us.forEach((u, i) => { u.order.x = places[i][0]; u.order.y = places[i][1]; }); b = time(() => sim.settle(us)); }
    console.log(`${n} units onto ${m}: the order as shipped ${a.toFixed(2)} ms, free places ${b.toFixed(2)} ms more, lattice points ${pick.last ? pick.last.nodes : 0}, holders near ${pick.last ? pick.last.holders : 0}`);
  }
}
const a = process.argv.slice(2);
if (a[0] === 'cost') cost();
else if (a[0] === 'show') show(a[1], +(a[2] || 0));
else table(+(a[0] || 20), a[1] ? a[1].split(',') : SCENES, a[2] ? JSON.parse(a[2]) : undefined);
