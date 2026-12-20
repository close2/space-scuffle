'use strict';
// P-3 driver (plan Amendment 12, evidence §P-3). Arm from P_OVERRIDE as for run.js (e.g. '{"loco":"catalog"}').
//   node p3.js <dev|tricky|workers|held> [seed]   one JSON line per case (ticks, completion, reversals, side flips)
//   node p3.js cmp <base.jsonl> <arm.jsonl>       criteria 1-3 per family: rev/1k and flips/1k <= 1.2x the base (<= 0.05
//                                                 where the base is 0), no new incomplete case, no finished case slower than 1.15x
const fs = require('fs');
if (process.argv[2] === 'cmp') {
  const load = (f) => fs.readFileSync(f, 'utf8').split('\n').filter(Boolean).map(l => JSON.parse(l));
  const a = load(process.argv[3]), b = load(process.argv[4]), fam = new Map(), bad = [], RO = ['t_chase', 't_overtake_push']; // report-only rows (B-410)
  if (a.length !== b.length) throw new Error('case lists differ');
  a.forEach((x, i) => { const y = b[i], ro = RO.includes(x.n), k = x.n.startsWith('t_') ? 'tricky' : x.n, tag = x.n + ' ' + JSON.stringify(x.p);
    if (ro) return; let F = fam.get(k); if (!F) fam.set(k, F = [0, 0, 0, 0, 0, 0, 0, 0]);
    F[0] += x.rev; F[1] += x.flips; F[2] += x.ticks * x.units; F[3] += y.rev; F[4] += y.flips; F[5] += y.ticks * y.units; F[6] += x.ticks; F[7] += y.ticks;
    if (x.complete && !y.complete) bad.push('new incomplete ' + tag);
    if (x.complete && !x.timedOut && y.ticks > 1.15 * x.ticks) bad.push(`time ${tag} ${x.ticks}->${y.ticks}`); });
  const lim = (v) => v > 0 ? 1.2 * v : 0.05;
  for (const [k, F] of fam) { const r0 = F[0] / F[2] * 1e3, f0 = F[1] / F[2] * 1e3, r1 = F[3] / F[5] * 1e3, f1 = F[4] / F[5] * 1e3;
    if (r1 > lim(r0) + 1e-9) bad.push(`${k} rev/1k ${r0.toFixed(2)}->${r1.toFixed(2)}`); if (f1 > lim(f0) + 1e-9) bad.push(`${k} flips/1k ${f0.toFixed(2)}->${f1.toFixed(2)}`);
    console.log(k.padEnd(10), `rev/1k ${r0.toFixed(2)}->${r1.toFixed(2)}  flips/1k ${f0.toFixed(2)}->${f1.toFixed(2)}  ticks ${F[6]}->${F[7]} (${(F[7] / F[6]).toFixed(3)})`); }
  console.log(bad.length ? 'FAIL: ' + bad.join('; ') : 'PASS');
} else {
  const { run, DEV, held, TRICKY } = require('./run.js');
  const set = process.argv[2], seed = +(process.argv[3] || 20261219);
  const WORKERS = [['choke', { type: 'worker' }], ['choke', { type: 'worker', n: 20, gapW: 1.75 }], ['headon', { type: 'worker', typeB: 'worker' }], ['headon', { type: 'worker', typeB: 'worker', cross: true }], ['p2_patrol', { type: 'worker' }]];
  const list = set === 'dev' ? DEV : set === 'tricky' ? TRICKY : set === 'workers' ? WORKERS : held(seed, 8);
  for (const [n, p] of list) { const r = run(n, p);
    const done = { blocked: !r.timedOut, choke: !r.timedOut, headon: !r.timedOut, fog: !r.timedOut, unreach: r.restedAt > 0 && r.driftAfterRest === 0, firing: r.stillMoving === 0, surround: p.mortal ? r.dead === (p.m || 6) : r.stillMoving <= 2 }[n];
    console.log(JSON.stringify({ n, p, ticks: r.ticks, timedOut: r.timedOut, complete: done === undefined ? !r.timedOut : done, units: r.units, rev: r.rev, revMax: r.revMax, flips: r.flips })); }
}
