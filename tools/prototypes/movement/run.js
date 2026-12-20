'use strict';
// node run.js [set] [filter]   set = dev | held | sum | tricky | ablate | perf | det | one <scenario> '<params json>'
const { P, TR } = require('./sim.js'); const { S, rng } = require('./scenarios.js');
const FP = { h: 0, n: 0 }; // ablation fingerprint: hash of every metric of every case (wall-clock excluded), so "changes nothing" is exact
const fpAdd = (str) => { for (let i = 0; i < str.length; i++) FP.h = (Math.imul(FP.h, 31) + str.charCodeAt(i)) | 0; FP.n++; };

function run(name, params) {
  const sc = S[name](params), sim = sc.sim; let t = 0, maxOv = 0, ovSum = 0, ovN = 0, enemyOv = 0, wallPen = 0, ovAt = '', ovBig = 0; const tmp = [];
  const t0 = process.hrtime.bigint();
  for (; t < sc.max; t++) {
    sim.step();
    for (const a of sim.units) { if (a.dead) continue; const w = sim.grid.wdAt(a.x, a.y) - TR(a.type); if (-w > wallPen) wallPen = -w;
      for (const b of sim.near(a, a.type.r + 1.1, tmp)) { if (b.id < a.id || b.dead) continue; const R = a.type.r + b.type.r, ov = (R - Math.hypot(a.x - b.x, a.y - b.y)) / R; if (ov <= 0) continue; if (a.player !== b.player) { if (ov > enemyOv) enemyOv = ov; } else { if (ov > maxOv) { maxOv = ov; ovAt = t + ':' + a.mode + '/' + b.mode; } ovSum += ov; ovN++; if (ov > 0.2) ovBig++; } } }
    if (sc.done()) { t++; break; }
  }
  const ms = Number(process.hrtime.bigint() - t0) / 1e6;
  const mv = sc.movers, sum = (k) => mv.reduce((a, u) => a + u.m[k], 0), mx = (k) => mv.reduce((a, u) => Math.max(a, u.m[k]), 0);
  const res = { ticks: t, timedOut: t >= sc.max, rev: sum('rev'), revMax: mx('rev'), flips: sum('flips'), wallTicks: sum('wall'), stuckTicks: sum('stuck'), stillTravel: +sim.units.reduce((a, u) => a + u.m.still, 0).toFixed(2),
    maxOv: +maxOv.toFixed(3), ovAt, ovBig, enemyOv: +enemyOv.toFixed(3), wallPen: +wallPen.toFixed(3), ...sc.check(), msPerTick: +(ms / t).toFixed(3), units: sim.units.length, coarse: sim.coarse ? { ...sim.coarse.stats } : null };
  const { msPerTick, coarse, ...det } = res; fpAdd(name + JSON.stringify(det)); run.last = sc; return res; // coarse-level counters (P-1) are reported, not fingerprinted
}
const DEV = [
  ['blocked', {}], ['blocked', { state: 'hold' }], ['blocked', { state: 'attack', kind: 'attack' }], ['blocked', { n: 5, off: 0.3 }], ['blocked', { kind: 'attack' }],
  ['choke', {}], ['choke', { n: 20, gapW: 1.75 }], ['choke', { n: 50, gapW: 3.25, len: 6 }],
  ['surround', {}], ['surround', { mortal: true }],
  ['firing', {}],
  ['headon', {}], ['headon', { cross: true }],
  ['unreach', {}], ['unreach', { type: 'rifle' }],
  ['fog', {}], ['fog', { sight: 2.5, n: 8 }],
];
// adversarial list: every t_ scenario with its defaults, plus the parameter variants DESIGN.md §7.1 cites
const TRICKY = Object.keys(S).filter(k => k.startsWith('t_')).map(k => [k, {}]).concat([['t_xcross', { n: 40, cols: 5 }], ['t_xcross', { n: 12, typeB: 'brute' }], ['t_overtake_push', { w: 4, n: 20 }]]);
function held(seed, k) { // parameters drawn from ranges never used while tuning
  const R = rng(seed), U = (a, b) => a + (b - a) * R(), I = (a, b) => Math.floor(U(a, b + 1)), pick = (a) => a[I(0, a.length - 1)]; const out = [];
  for (let i = 0; i < k; i++) {
    out.push(['blocked', { n: I(2, 7), off: U(-0.6, 0.6), gap: U(0.76, 1.3), state: pick(['idle', 'hold']), type: pick(['runner', 'blade', 'lancer', 'brute']), angle: U(-0.7, 0.7) }]);
    out.push(['choke', { n: I(20, 50), gapW: U(1.6, 4), cols: I(8, 20), len: U(0.5, 8), type: pick(['runner', 'rifle', 'blade']), seed: I(1, 1e6) }]);
    out.push(['surround', { n: I(40, 120), m: I(2, 8), sp: U(2.6, 7), type: pick(['runner', 'blade']), seed: I(1, 1e6) }]);
    out.push(['firing', { n: I(12, 45), foesN: I(3, 10), type: pick(['rifle', 'lancer']), seed: I(1, 1e6) }]);
    out.push(['headon', { n: I(8, 35), cross: R() < 0.5, cols: I(3, 8), type: pick(['runner', 'rifle', 'blade']), typeB: pick(['runner', 'slow', 'blade']), seed: I(1, 1e6) }]);
    out.push(['unreach', { type: pick(['runner', 'rifle', 'lancer']), ty: U(14, 26) }]);
    out.push(['fog', { sight: U(2, 10), n: I(1, 16), type: pick(['runner', 'rifle', 'blade']), seed: I(1, 1e6) }]);
  }
  return out;
}
function summary(list, brief) { const agg = {};
  for (const [n, p] of list) { const r = run(n, p), a = agg[n] || (agg[n] = { cases: 0, timedOut: 0, unitTicks: 0, rev: 0, revMax: 0, flips: 0, wall: 0, stuck: 0, maxOv: 0, ovBig: 0, enemyOv: 0, pushedOut: 0, holdMoved: 0, notes: [] });
    const movers = r.units; a.cases++; a.unitTicks += r.ticks * movers; a.rev += r.rev; a.revMax = Math.max(a.revMax, r.revMax); a.flips += r.flips; a.wall += r.wallTicks; a.stuck += r.stuckTicks; a.maxOv = Math.max(a.maxOv, r.maxOv); a.ovBig += r.ovBig; a.enemyOv = Math.max(a.enemyOv, r.enemyOv); a.pushedOut += r.pushedOut || 0; a.holdMoved += r.holdMoved || 0;
    const done = { blocked: !r.timedOut, choke: !r.timedOut, headon: !r.timedOut, fog: !r.timedOut, unreach: r.restedAt > 0 && r.driftAfterRest === 0, firing: r.stillMoving === 0, surround: p.mortal ? r.dead === (p.m || 6) : r.stillMoving <= 2 }[n]; if (!done) { a.timedOut++; a.notes.push(JSON.stringify(p) + ' -> ' + fmt(r)); }
    if (n === 'surround') { a.fill = (a.fill || []).concat(r.fillSecs); a.att = (a.att || []).concat(r.attacking + '/' + (r.units - (p.m || 6))); } if (n === 'blocked') { a.detour = Math.max(a.detour || 0, r.detour); a.postsMoved = Math.max(a.postsMoved || 0, r.postsMoved); } if (n === 'choke') { a.flow = (a.flow || []).concat(r.flow); a.wallBefore = (a.wallBefore || 0) + r.wallBefore; a.wallInside = (a.wallInside || 0) + r.wallInside; } }
  for (const [n, a] of Object.entries(agg)) { const k = a.unitTicks / 1000; console.log(n.padEnd(9), `cases=${a.cases} incomplete=${a.timedOut} rev/1k=${(a.rev / k).toFixed(2)} revMax=${a.revMax} flips/1k=${(a.flips / k).toFixed(2)} wall/1k=${(a.wall / k).toFixed(1)} stuck/1k=${(a.stuck / k).toFixed(1)} maxOv=${a.maxOv} ovBig=${a.ovBig} enemyOv=${a.enemyOv} pushedOut=${a.pushedOut} holdMoved=${a.holdMoved}` + (a.fill ? ' fillSecs=' + a.fill.join(',') + ' att=' + a.att.join(',') : '') + (a.detour ? ' worstDetour=' + a.detour + ' friendsDisplaced=' + a.postsMoved : '') + (a.flow ? ' flow=' + a.flow.join(',') + ' wallBefore=' + a.wallBefore + ' wallInside=' + a.wallInside : '')); if (!brief) for (const x of a.notes) console.log('     INCOMPLETE', x.slice(0, 330)); } }
const fmt = (o) => Object.entries(o).map(([k, v]) => k + '=' + v).join(' ');
if (process.env.P_OVERRIDE) Object.assign(P, JSON.parse(process.env.P_OVERRIDE)); // e.g. P_OVERRIDE='{"groupField":true}' node run.js sum held 20261219
const set = require.main === module ? (process.argv[2] || 'dev') : 'none', filt = process.argv[3];
if (set === 'one') console.log(fmt(run(filt, JSON.parse(process.argv[4] || '{}'))));
if (set === 'dev' || set === 'held') {
  const list = set === 'dev' ? DEV : held(+(process.argv[4] || 20261219), 6);
  for (const [n, p] of list) { if (filt && filt !== 'all' && n !== filt) continue; console.log(n.padEnd(9), JSON.stringify(p)); console.log('   ', fmt(run(n, p))); }
} else if (set === 'sum') { summary(filt === 'dev' ? DEV : held(+(process.argv[4] || 20261219), 8)); console.log('FINGERPRINT ' + (FP.h >>> 0).toString(16) + ' cases=' + FP.n);
} else if (set === 'tricky') {
  for (const [n, p] of TRICKY) { if (filt && n !== filt) continue; console.log(n, Object.keys(p).length ? JSON.stringify(p) : ''); console.log('   ', fmt(run(n, p))); }
} else if (set === 'perf') {
  for (const [n, p] of [['crowd400', {}], ['surround', {}]]) { const sc = S[n](p); const t0 = process.hrtime.bigint(); let t = 0; for (; t < 400; t++) { sc.sim.step(); sc.done(); } const ms = Number(process.hrtime.bigint() - t0) / 1e6, c = sc.sim.c, U = sc.sim.units.length;
    console.log(n, 'units', U, 'ms/tick(JS)', (ms / t).toFixed(2), 'per unit-tick: steer calls', (c.steerU / t / U).toFixed(2), 'neighbours scanned', (c.steerN / t / U).toFixed(1), 'intervals', (c.steerI / t / U).toFixed(1), 'contact pair tests', (c.pairN / t / U).toFixed(1), 'route queries', (c.route / t / U).toFixed(2), 'fields built', sc.sim.beliefs[0].builds); }
} else if (set === 'ablate') {
  const base = { ...P }, list = DEV.concat(held(777, 3)), want = filt ? filt.split(',') : null;
  // Rows: the original tunables, P-0's (plan 2026-12-20-cleanroom-movement D-9: each other tunable switched off or moved
  // a factor of 2-4 either side) and the design author's rows of 2026-12-20 (REPLY-TO-SPACE-SCUFFLE.md). `closeUp`,
  // `queueGap`, `slots` and `mfield` were deleted with the reservation path (ABLATIONS.md), so their rows are gone.
  const vars = { baseline: {}, noBugCommit: { bug: false }, commitTtl0: { bug: false, commitTtl: 0 }, noFollow: { follow: false }, noWallCost: { wallK: 0 }, noRightBias: { rightBias: false }, soft0: { soft: 0 }, soft25: { soft: 0.25 }, rigidAnchored: { nudge: 0 }, alwaysPush: { softMax: 0 }, neverPush: { softMax: 9 }, noLead: { lead: 0 },
    fieldPerSpot: { groupField: false }, noFieldFeas: { mfFeas: false }, noMergeTol: { mergeTol: 0, arcWiden: 0 }, quarterRadiusClasses: { rq: 0.25 }, quarterRadiusClassesClamp: { rq: 0.25, rqClamp: true },
    noSteering: { steering: false }, look1_5: { look: 1.5 }, look6: { look: 6 }, margin0: { margin: 0 }, margin0_2: { margin: 0.2 },
    followGap0_3: { followGap: 0.3 }, followGap1_2: { followGap: 1.2 }, creep0: { creep: 0 }, creep0_6: { creep: 0.6 },
    wallD0_5: { wallD: 0.5 }, wallD2: { wallD: 2 }, chain14: { chain: 14 }, chain56: { chain: 56 },
    slotPad0: { slotPad: 0 }, slotPad0_1: { slotPad: 0.1 }, noRetarget: { retarget: false },
    mfEvery1: { mfEvery: 1 }, mfEvery32: { mfEvery: 32 }, mfRounds1: { mfRounds: 1 }, mfRounds6: { mfRounds: 6 }, mfRanks1: { mfRanks: 1 }, mfRanks6: { mfRanks: 6 }, noMfSpill: { mfSpill: false }, noMfHard: { mfHard: false },
    noGapFill: { gapFill: false }, noRouteOwnsHold: { routeOwnsHold: false } };
  for (const [vn, vp] of Object.entries(vars)) { if (want && !want.includes(vn) && !(vn === 'baseline' && want.includes('baseline'))) continue; Object.assign(P, base, vp); FP.h = 0; FP.n = 0; console.log('## ' + vn); summary(list, true); console.log('FINGERPRINT ' + vn + ' ' + (FP.h >>> 0).toString(16) + ' cases=' + FP.n); }
} else if (set === 'det') {
  const h = (name, p) => { const sc = S[name](p); let acc = 0, lattice = true; for (let t = 0; t < 400; t++) { sc.sim.step(); sc.done(); for (const u of sc.sim.units) { acc = (Math.imul(acc, 31) + Math.round(u.x * 4096) + Math.imul(Math.round(u.y * 4096), 7919)) | 0; if (Math.abs(u.x * 4096 - Math.round(u.x * 4096)) > 1e-9) lattice = false; } } return acc + ' lattice=' + lattice; };
  for (const [n, p] of [['surround', {}], ['choke', {}], ['firing', {}]]) console.log(n, h(n, p), '|', h(n, p));
}
module.exports = { run, DEV, held, TRICKY };
