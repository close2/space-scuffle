'use strict';
// P-1 (plan 2026-12-20-cleanroom-movement §6): the large map. `assets/maps/showcase_canyon.scmap.ron` (64×64 cells) is
// read at run time and scaled 4× to 256×256 world units (1024×1024 fine cells of 1/4 unit): unpathable cells become
// rock, a level change between two orthogonal neighbours becomes a cliff wall 1 unit thick (half on each side) unless
// one of the two cells is a ramp whose direction runs along that step. Ramps and the plateau keep their shape; this is
// a model of the map's features for routing cost, not the simulation's traversal rules (sim_map::traversal).
const fs = require('fs'), path = require('path');
const MAP = path.join(__dirname, '../../../assets/maps/showcase_canyon.scmap.ron');
function layer(src, name) { const m = src.match(new RegExp('\\n    ' + name + ': \\[([^\\]]*)\\]')); if (!m) throw new Error('layer ' + name + ' missing in ' + MAP); return [...m[1].matchAll(/"([^"]*)"/g)].map(x => x[1]); }
function readCanyon() { const src = fs.readFileSync(MAP, 'utf8'); const lv = layer(src, 'levels'), rp = layer(src, 'ramps'), fl = layer(src, 'flags');
  const W = lv[0].length, H = lv.length; if (rp.length !== H || fl.length !== H) throw new Error('layer sizes differ');
  return { W, H, level: (x, y) => +lv[y][x], ramp: (x, y) => rp[y][x], path: (x, y) => (parseInt(fl[y][x], 16) & 2) !== 0 }; }
// Blocks the scaled canyon into `grid` (a sim Grid of 64*S world units square). S = world units per map cell.
function stampCanyon(grid, S = 4) { const M = readCanyon(), T = 0.5; // T: half the cliff wall thickness (world units)
  for (let y = 0; y < M.H; y++) for (let x = 0; x < M.W; x++) {
    if (!M.path(x, y)) { grid.rect(x * S, y * S, (x + 1) * S, (y + 1) * S, 1); continue; }
    for (const [dx, dy] of [[1, 0], [0, 1]]) { const nx = x + dx, ny = y + dy; if (nx >= M.W || ny >= M.H || !M.path(nx, ny)) continue;
      if (M.level(x, y) === M.level(nx, ny)) continue; const ra = M.ramp(x, y), rb = M.ramp(nx, ny), along = dx ? 'EW' : 'NS';
      if ((ra !== '.' && along.includes(ra)) || (rb !== '.' && along.includes(rb))) continue;
      if (dx) grid.rect(nx * S - T, y * S, nx * S + T, (y + 1) * S, 1); else grid.rect(x * S, ny * S - T, (x + 1) * S, ny * S + T, 1); } }
  return M; }
module.exports = { readCanyon, stampCanyon, MAP };

// ---------------------------------------------------------------- P-1 large-map scenarios (registered into scenarios.js's S)
function register(S, Sim, rng) {
  const block = (sim, type, player, n, x, y, cols, sp) => { const out = []; for (let i = 0; i < n; i++) { const c = i % cols, r = Math.floor(i / cols); out.push(sim.add(type, player, x + r * sp, y + (c - (cols - 1) / 2) * sp)); } return out; };
  const allIdle = (us) => us.every(u => u.dead || u.mode !== 'move');
  const canyon = () => { const sim = new Sim(256, 256); sim.grid.border(); stampCanyon(sim.grid);
    sim.grid.rect(152, 32, 155, 37); sim.grid.rect(152, 43, 155, 48); // crowd400's choke (3-unit wall, 6-unit gap) across the top of the north-east ramp
    return sim; };
  const sameComp = (sim, r, pts) => { const B = sim.beliefs[0], L = B.comp(r), g = B.g, l0 = L[g.cell(pts[0][0], pts[0][1])]; if (!l0) throw new Error('bigmap: point in rock ' + pts[0]); for (const p of pts) if (L[g.cell(p[0], p[1])] !== l0) throw new Error('bigmap: point ' + p + ' not connected to ' + pts[0]); };
  const GOAL = [215, 45], START = [45, 205];
  // the criterion scene: 400 runners from the south-west high ground to the north-east high ground through both ramps and the choke
  S.big_choke = (p = {}) => { const { n = 400 } = p; const sim = canyon(); sim.ready(); sameComp(sim, 0.375, [START, GOAL]);
    const us = block(sim, 'runner', 0, n, START[0], START[1], 25, 0.95); sim.order(us, { kind: 'move', x: GOAL[0], y: GOAL[1] });
    return { sim, max: 9000, movers: us, goal: GOAL, done: () => allIdle(us), check: () => ({ through: us.filter(u => u.x > 155 && u.y < 100).length + '/' + n, arrivedT: sim.tick }) }; };
  // the same route with three structures the player has not seen standing on it: the belief changes during the order
  S.big_fog = (p = {}) => { const { n = 120 } = p; const sim = canyon(); sim.ready();
    for (const s of [[112, 140, 150, 146], [96, 96, 136, 102], [126, 52, 134, 76]]) sim.addStruct(...s);
    sim.beliefs[0].rebuild(sim, 0); const B = sim.beliefs[0]; // connectivity with everything known (then forget the structures again)
    for (const s of sim.structs) s.seen[0] = 1; B.rebuild(sim, 0); sameComp(sim, 0.375, [START, GOAL]); for (const s of sim.structs) s.seen[0] = 0; B.rebuild(sim, 0);
    const us = block(sim, 'runner', 0, n, START[0], START[1], 15, 0.95); sim.order(us, { kind: 'move', x: GOAL[0], y: GOAL[1] });
    return { sim, max: 9000, movers: us, goal: GOAL, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n, reveals: sim.log.filter(l => l[1] === 'reveal').length }) }; };
  // eight groups (six of runners, two of radius-1 brutes) ordered at tick 1 to eight goals and re-ordered at tick 500 to eight others
  S.big_multi = (p = {}) => { const { seed = 1 } = p; const sim = canyon(); sim.ready(); const R = rng(seed), g = sim.grid, cand = [];
    const L1 = sim.beliefs[0].comp(1.0), main = (() => { const cnt = new Map(); for (const l of L1) if (l) cnt.set(l, (cnt.get(l) || 0) + 1); return [...cnt].sort((a, b) => b[1] - a[1])[0][0]; })();
    for (let y = 12; y < 256; y += 16) for (let x = 12; x < 256; x += 16) if (g.wdAt(x, y) >= 6.5 && L1[g.cell(x, y)] === main) cand.push([x, y]);
    const pick = () => cand.splice(Math.floor(R() * cand.length), 1)[0], groups = [];
    for (let i = 0; i < 8; i++) { const st = pick(), type = i < 6 ? 'runner' : 'brute', sp = i < 6 ? 1.0 : 2.1; let g1, g2; do { g1 = pick(); } while (Math.hypot(g1[0] - st[0], g1[1] - st[1]) < 100 && cand.length);
      do { g2 = pick(); } while (Math.hypot(g2[0] - g1[0], g2[1] - g1[1]) < 100 && cand.length); groups.push({ us: block(sim, type, 0, 25, st[0] - 2 * sp, st[1], 5, sp), g1, g2 }); }
    for (const G of groups) sim.order(G.us, { kind: 'move', x: G.g1[0], y: G.g1[1] });
    const all = [].concat(...groups.map(G => G.us)); let second = false;
    return { sim, max: 9000, movers: all, groups, done: () => { if (!second && sim.tick >= 500) { second = true; for (const G of groups) sim.order(G.us, { kind: 'move', x: G.g2[0], y: G.g2[1] }); } return second && sim.tick > 502 && allIdle(all); },
      check: () => ({ arrived: all.filter(u => u.order.arrived).length + '/' + all.length }) }; };
}
module.exports.register = register;
