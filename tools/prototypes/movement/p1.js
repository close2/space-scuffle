'use strict';
// P-1 driver (plan 2026-12-20-cleanroom-movement §6; pre-registration in docs/evidence/2026-12-20-cleanroom-movement.md §P-1).
//   node p1.js cases <set> <out.json>          set = dev | tricky | held:<seed>; mode from P_OVERRIDE (e.g. '{"coarse":"tile"}')
//   node p1.js check <armDir> <baseDir> [sets]  §9.4 rows: arm run vs the 'full' reference, per set; criterion 2 (worst tick)
//   node p1.js big <scenario> <out.json> ['{params}']   large-map run: per-order cells vs a full-map field, worst tick,
//                                              route length of every 8th unit (point walker, arm field vs full-map field)
const fs = require('fs');
const { P } = require('./sim.js'); const { S } = require('./scenarios.js'); const { run, DEV, held } = require('./run.js'); const { INF } = require('./coarse.js');
if (process.env.P_OVERRIDE) Object.assign(P, JSON.parse(process.env.P_OVERRIDE));
const [cmd, a1, a2, a3] = process.argv.slice(2);
const listOf = (set) => set === 'dev' ? DEV : set === 'tricky' ? Object.keys(S).filter(k => k.startsWith('t_')).map(k => [k, {}]) : held(+set.split(':')[1], 8);
const strip = (r) => { const { msPerTick, ...o } = r; return o; };

if (cmd === 'cases') { const out = []; for (const [n, p] of listOf(a1)) out.push({ n, p, r: strip(run(n, p)) }); fs.writeFileSync(a2, JSON.stringify({ P: { coarse: P.coarse, budget: P.budget, tile: P.tile, dil: P.dil, stale: P.stale }, set: a1, cases: out })); console.log('wrote', a2, out.length, 'cases'); }

// ---------------------------------------------------------------- §9.4 check
function fam(cases) { const A = {}; for (const { n, p, r } of cases) { const a = A[n] || (A[n] = { cases: [], ut: 0, rev: 0, revMax: 0, flips: 0, wall: 0, maxOv: 0, ovBig: 0, enemyOv: 0, pushedOut: 0, holdMoved: 0, inc: 0 }); a.cases.push({ p, r }); a.ut += r.ticks * r.units; a.rev += r.rev; a.revMax = Math.max(a.revMax, r.revMax); a.flips += r.flips; a.wall += r.wallTicks; a.maxOv = Math.max(a.maxOv, r.maxOv); a.ovBig += r.ovBig; a.enemyOv = Math.max(a.enemyOv, r.enemyOv); a.pushedOut += r.pushedOut || 0; a.holdMoved += r.holdMoved || 0;
    const done = { blocked: !r.timedOut, choke: !r.timedOut, headon: !r.timedOut, fog: !r.timedOut, unreach: r.restedAt > 0 && r.driftAfterRest === 0, firing: r.stillMoving === 0, surround: p.mortal ? r.dead === (p.m || 6) : r.stillMoving <= 2 }[n]; if (done === false) a.inc++; }
  for (const a of Object.values(A)) { a.rev1k = a.rev / (a.ut / 1000); a.wall1k = a.wall / (a.ut / 1000); } return A; }
function check94(arm, base, set, out) { const A = fam(arm), B = fam(base), row = (fam, name, ok, detail) => out.push({ set, fam, name, ok, detail });
  const tickMax = Math.max(0, ...arm.map(c => c.r.coarse ? c.r.coarse.tickMax : 0)); row('all', 'worst tick <= budget (criterion 2)', P.budget <= 0 || tickMax <= P.budget, 'worst ' + tickMax + ' budget ' + P.budget);
  if (set === 'tricky') { // adversarial: same completions; times <= 1.25x; revMax <= max(2x, 4); t_chase and t_overtake_push report only
    const bm = new Map(base.map(c => [c.n, c.r])); for (const { n, r } of arm) { const b = bm.get(n), info = n === 't_chase' || n === 't_overtake_push';
      const sameDone = r.timedOut === b.timedOut && JSON.stringify(r.arrived ?? r.through ?? '') === JSON.stringify(b.arrived ?? b.through ?? '');
      const okT = r.timedOut || r.ticks <= 1.25 * b.ticks, okR = r.revMax <= Math.max(2 * b.revMax, 4);
      row(n, info ? 'report only (bug row)' : 'completion, time, revMax', info ? null : sameDone && okT && okR, `ticks ${r.ticks}/${b.ticks} revMax ${r.revMax}/${b.revMax} done ${r.arrived ?? r.through ?? (r.timedOut ? 'timeout' : 'ok')}/${b.arrived ?? b.through ?? (b.timedOut ? 'timeout' : 'ok')}`); } return; }
  for (const [n, a] of Object.entries(A)) { const b = B[n];
    row(n, 'incomplete 0', a.inc === 0, 'incomplete ' + a.inc + ' (ref ' + b.inc + ')');
    row(n, 'pushedOut 0, holdMoved 0', a.pushedOut === 0 && a.holdMoved === 0, a.pushedOut + ', ' + a.holdMoved);
    row(n, 'enemyOv <= 0.03', a.enemyOv <= 0.03, '' + a.enemyOv);
    row(n, 'maxOv <= 0.35', a.maxOv <= 0.35, '' + a.maxOv);
    row(n, 'ovBig <= 2x ref', a.ovBig <= 2 * b.ovBig, a.ovBig + ' vs ' + b.ovBig);
    const per = (f) => a.cases.map((c, i) => f(c.r, b.cases[i].r, c.p));
    if (n === 'blocked') { row(n, 'rev 0, flips 0', a.rev === 0 && a.flips === 0, a.rev + ', ' + a.flips); const d = Math.max(...a.cases.map(c => c.r.detour)); row(n, 'worst detour <= 1.20', d <= 1.2, '' + d);
      const st = Math.max(...a.cases.map(c => c.r.stillTravel)); row(n, 'friends displaced <= 0.05 (as max stillTravel of idle/holding units, run.js has no per-friend metric)', st <= 0.05 || st <= Math.max(...b.cases.map(c => c.r.stillTravel)), st + ' (ref ' + Math.max(...b.cases.map(c => c.r.stillTravel)) + ')'); }
    if (n === 'choke') { row(n, 'rev/1k <= 1.5', a.rev1k <= 1.5, a.rev1k.toFixed(2)); row(n, 'revMax <= 4', a.revMax <= 4, '' + a.revMax);
      const fl = per((r, q) => [r.flow, q.flow]); row(n, 'flow >= 0.85x ref per case', fl.every(([x, y]) => x >= 0.85 * y), fl.map(([x, y]) => x + '/' + y).join(' '));
      row(n, 'wall contact <= 2x ref (all wall ticks; run.js does not split before/inside the gap)', a.wall1k <= 2 * b.wall1k, a.wall1k.toFixed(1) + ' vs ' + b.wall1k.toFixed(1)); }
    if (n === 'surround') { const at = per((r, q) => [r.attacking, q.attacking]); row(n, 'attackers >= 0.9x ref per case', at.every(([x, y]) => x >= 0.9 * y), at.map(([x, y]) => x + '/' + y).join(' '));
      const fi = per((r, q) => [r.fillSecs, q.fillSecs]); row(n, 'time to 90% of peak <= 1.25x', fi.every(([x, y]) => x <= 1.25 * y + 1e-9), fi.map(([x, y]) => x + '/' + y).join(' '));
      row(n, 'rev/1k <= 6', a.rev1k <= 6, a.rev1k.toFixed(2)); row(n, 'revMax <= 1.5x ref', a.revMax <= 1.5 * b.revMax, a.revMax + ' vs ' + b.revMax); }
    if (n === 'firing') row(n, 'revMax <= 1.5x ref', a.revMax <= 1.5 * b.revMax, a.revMax + ' vs ' + b.revMax);
    if (n === 'headon') { row(n, 'rev/1k <= 1.0', a.rev1k <= 1.0, a.rev1k.toFixed(2)); row(n, 'revMax <= 4', a.revMax <= 4, '' + a.revMax); }
    if (n === 'unreach') row(n, 'rev 0, travel after rest 0', a.rev === 0 && a.cases.every(c => c.r.driftAfterRest === 0), a.rev + ', ' + a.cases.map(c => c.r.driftAfterRest).join(','));
    if (n === 'fog') { row(n, 'revMax <= 2', a.revMax <= 2, '' + a.revMax); const fz = per((r, q) => [r.frozenTicks, q.frozenTicks]); row(n, 'frozen ticks at discovery <= 10', fz.every(([x]) => x <= 10), fz.map(([x, y]) => x + '/' + y).join(' ')); }
  } }
if (cmd === 'check') { const sets = (a3 || 'dev,tricky,held:20261219,held:9600001,held:9600002,held:9600003,held:9600004').split(','), out = [];
  for (const set of sets) { const f = (d) => JSON.parse(fs.readFileSync(d + '/' + set.replace(':', '_') + '.json')); const A = f(a1), B = f(a2); if (A.P.budget !== undefined) P.budget = A.P.budget; check94(A.cases, B.cases, set, out); }
  const fails = out.filter(o => o.ok === false); for (const o of out) console.log((o.ok === null ? 'INFO' : o.ok ? 'pass' : 'FAIL').padEnd(5), o.set.padEnd(14), o.fam.padEnd(16), o.name, '|', o.detail);
  console.log('SUMMARY', a1, 'rows', out.length, 'fail', fails.length); }

// ---------------------------------------------------------------- large maps
function routeDir(g, f, L, x, y, gx, gy, r) { // the route query's geometry (sim.js route): straight when visible, else the field chain
  const ddx = gx - x, ddy = gy - y, dd = Math.hypot(ddx, ddy); if (g.los(x, y, gx, gy, r)) return [ddx / dd, ddy / dd];
  let uc = g.cell(x, y); if (!L[uc]) { let best = 1e9; for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) { const c = uc + dy * g.w + dx; if (L[c]) { const d = Math.hypot(g.cx(c) - x, g.cy(c) - y); if (d < best) { best = d; uc = c; } } } }
  if (!f || f[uc] >= INF) return null; let c = uc, tx = g.cx(uc), ty = g.cy(uc), seen = false;
  for (let s = 0; s < P.chain; s++) { let bn = -1, bd = f[c]; const xx = c % g.w;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) { if (!dx && !dy) continue; const nx = xx + dx; if (nx < 0 || nx >= g.w) continue; const nc = c + dy * g.w + dx; if (nc < 0 || nc >= f.length || f[nc] >= bd) continue; if (dx && dy && (f[c + dx] >= INF || f[c + dy * g.w] >= INF)) continue; bd = f[nc]; bn = nc; }
    if (bn < 0) break; c = bn; if ((s & 1) === 1 || s < 2) { if (g.los(x, y, g.cx(c), g.cy(c), r)) { tx = g.cx(c); ty = g.cy(c); seen = true; } else if (seen) break; } }
  const ex = tx - x, ey = ty - y, el = Math.hypot(ex, ey) || 1; return [ex / el, ey / el]; }
function walk(g, L, field, sx, sy, gx, gy, r) { let x = sx, y = sy, len = 0, straight = 0;
  for (let k = 0; k < 12000; k++) { if (Math.hypot(gx - x, gy - y) < 0.5) return { len: len + Math.hypot(gx - x, gy - y), straight };
    let d = routeDir(g, field(x, y), L, x, y, gx, gy, r); if (!d) { straight++; const l = Math.hypot(gx - x, gy - y); d = [(gx - x) / l, (gy - y) / l]; }
    const ox = x, oy = y; x += d[0] * 0.25; y += d[1] * 0.25;
    for (let i = 0; i < 2; i++) { const w = g.wdAt(x, y); if (w >= r) break; const e = 0.08, ggx = g.wdAt(x + e, y) - g.wdAt(x - e, y), ggy = g.wdAt(x, y + e) - g.wdAt(x, y - e), gl = Math.hypot(ggx, ggy); if (gl < 1e-9) break; x += ggx / gl * (r - w); y += ggy / gl * (r - w); }
    len += Math.hypot(x - ox, y - oy); }
  return { len, straight, failed: true }; }
function routeLengths(name, params) { // every 8th unit: point walk with the whole-map field and with the arm's field (built at once, no budget)
  const mode = P.coarse, sc = S[name](params), sim = sc.sim, us = sc.movers.filter(u => u.id % 8 === 0), u0 = us[0], B = sim.beliefs[0], g = B.g, r = u0.type.r, L = B.comp(r), gc = g.cell(u0.order.gx, u0.order.gy);
  const full = B.field(gc, r); let fullCells = 0; for (const v of full) if (v < INF) fullCells++;
  const out = { mode, sampled: us.length, fullCells, sumFull: 0, sumArm: 0, worst: 0, worstId: -1, failed: 0, straightSteps: 0 };
  if (mode === 'full') return out; sim.coarse.sync = true;
  const armField = (x, y) => { const uc = g.cell(x, y), fake = { x, y, player: 0, order: u0.order, type: u0.type, dead: true }; const f = sim.coarse.field(fake, B, gc, r, uc, true); return f ? f.dist : null; };
  for (const u of us) { const a = walk(g, L, () => full, u.x, u.y, u0.order.gx, u0.order.gy, r), b = walk(g, L, armField, u.x, u.y, u0.order.gx, u0.order.gy, r);
    out.sumFull += a.len; out.sumArm += b.len; if (a.failed || b.failed) out.failed++; out.straightSteps += b.straight; const q = b.len / a.len; if (q > out.worst) { out.worst = +q.toFixed(4); out.worstId = u.id; } }
  out.ratio = +(out.sumArm / out.sumFull).toFixed(4); out.sumFull = +out.sumFull.toFixed(1); out.sumArm = +out.sumArm.toFixed(1); return out; }
if (cmd === 'big') { const params = JSON.parse(a3 || '{}'), t0 = Date.now(), r = run(a1, params), sc = run.last, sim = sc.sim, res = { scenario: a1, params, P: { coarse: P.coarse, budget: P.budget, tile: P.tile, dil: P.dil, stale: P.stale, extAttach: P.extAttach }, r: strip(r), msPerTick: r.msPerTick, wallSecs: (Date.now() - t0) / 1000 };
  res.notReadyUnitTicks = sim.units.reduce((a, u) => a + (u.notReady || 0), 0);
  if (sim.coarse) { res.orders = []; const ref = S[a1](params).sim; // the initial belief grid: the denominator's full-map field
    for (const s of sim.coarse.perGoal.values()) { const f = ref.beliefs[s.player].field(s.gc, s.r); let n = 0; for (const v of f) if (v < INF) n++; res.orders.push({ r: s.r, goal: [+(ref.grid.cx(s.gc)).toFixed(2), +(ref.grid.cy(s.gc)).toFixed(2)], versions: s.versions, ext: s.ext, cells: s.cells + s.searchCells, fullField: n, ratio: +((s.cells + s.searchCells) / n).toFixed(4), firstTick: s.firstTick, readyTick: s.readyTick, tiles0: s.tiles0, extTiles: s.extTiles, attached: s.attached }); } }
  if (a1 === 'big_choke') res.route = routeLengths(a1, params);
  fs.writeFileSync(a2, JSON.stringify(res, null, 1)); console.log(JSON.stringify(res)); }

// ---------------------------------------------------------------- report: markdown table of every large-map run in a directory
if (cmd === 'report') { const files = fs.readdirSync(a1).filter(f => f.endsWith('.json')).sort();
  console.log('| run | ticks | done | orders: cells / full-map field (ratio) | worst tick / budget | not-ready unit-ticks | route sum arm/full (worst unit) | rev/1k, revMax | ext (attached) | abstract nodes | maint cells | load-time (tile init cells / mesh points, ms) |');
  console.log('|---|---|---|---|---|---|---|---|---|---|---|---|');
  for (const f of files) { const x = JSON.parse(fs.readFileSync(a1 + '/' + f)), r = x.r, c = r.coarse, o = x.orders || [];
    const ord = o.map(q => `${q.cells}/${q.fullField} (${q.ratio})`).join('; '), worstOrd = o.length ? Math.max(...o.map(q => q.ratio)) : 0;
    console.log(`| ${f.replace('.json', '')} | ${r.ticks}${r.timedOut ? ' (timeout)' : ''} | ${r.through || r.arrived} | ${o.length > 2 ? 'max ' + worstOrd + ' over ' + o.length + ' keys' : ord} | ${c.tickMax} / ${x.P.budget || '∞'} | ${x.notReadyUnitTicks} | ${x.route ? x.route.ratio + ' (' + x.route.worst + ')' : '—'} | ${(r.rev / (r.ticks * r.units / 1000)).toFixed(2)}, ${r.revMax} | ${c.ext} (${o.reduce((a, q) => a + (q.attached || 0), 0)}) | ${c.nodes} | ${c.maint} | ${c.initCells || c.meshPts} / ${c.meshMs} |`); } }
