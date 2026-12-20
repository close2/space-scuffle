'use strict';
// P-1c driver (plan 2026-12-20-cleanroom-movement Amendment 6 (d); pre-registration in
// docs/evidence/2026-12-20-cleanroom-movement.md §P-1c.1): component labels from the tile graph vs the whole-map flood.
//   node p1c.js check <set> [out.json]   set = dev | tricky | held:<seed> | big_fog | big_multi
//       criterion 1 (partition equal after map load and every belief change) with compGraph and compCheck on;
//       the big scenes run with coarse 'tile' and also report criterion 3 (cell visits at map load and per change)
//   node p1c.js selftest                 the checker must see a mismatch when the portals are dropped
const fs = require('fs');
const { P } = require('./sim.js'); const C = require('./coarse.js'); const { run, DEV, held, TRICKY } = require('./run.js');
const [cmd, set, out] = process.argv.slice(2);
const listOf = (s) => s === 'dev' ? DEV : s === 'tricky' ? TRICKY : s.startsWith('held:') ? held(+s.split(':')[1], 8) : [[s, {}]];
const reset = () => { const S = C.compStats; S.builds = 0; S.buildVisits = 0; S.buildCells = 0; S.changes = []; S.checks = 0; S.mismatches = 0; S.mismatchAt = []; };

function check(s) {
  Object.assign(P, { compGraph: true, compCheck: true }, s.startsWith('big_') ? { coarse: 'tile' } : {});
  const S = C.compStats, tot = { set: s, cases: 0, builds: 0, checks: 0, mismatches: 0, changes: 0, mismatchAt: [], buildMaxRatio: 0, perCase: [] }, changes = [];
  for (const [n, p] of listOf(s)) { reset(); const r = run(n, p); tot.cases++; tot.builds += S.builds; tot.checks += S.checks; tot.mismatches += S.mismatches; tot.changes += S.changes.length;
    tot.mismatchAt.push(...S.mismatchAt.map(m => n + ' ' + JSON.stringify(p) + ' ' + m)); tot.buildMaxRatio = Math.max(tot.buildMaxRatio, S.buildVisits / S.buildCells);
    changes.push(...S.changes); tot.perCase.push({ n, p, ticks: r.ticks, builds: S.builds, checks: S.checks, mismatches: S.mismatches, changes: S.changes.length }); }
  if (changes.length) { const ratios = changes.map(c => c.visits / c.cells);
    tot.cost = { changeClassPairs: changes.length, meanRelabelRatio: +(ratios.reduce((a, b) => a + b, 0) / ratios.length).toFixed(5), maxRelabelRatio: +Math.max(...ratios).toFixed(5),
      allWithinDirty: changes.every(c => c.visits <= c.dirtyCells), allOnePortalPass: changes.every(c => c.portals === c.portalCount),
      meanDirtyTiles: +(changes.reduce((a, c) => a + c.dirtyTiles, 0) / changes.length).toFixed(1), tiles: changes[0].tiles, meanPortals: Math.round(changes.reduce((a, c) => a + c.portals, 0) / changes.length),
      meanRegions: Math.round(changes.reduce((a, c) => a + c.regions, 0) / changes.length), changes: changes.map(c => ({ r: c.r, player: c.player, v: c.version, visits: c.visits, dirtyTiles: c.dirtyTiles, dirtyCells: c.dirtyCells, portals: c.portals })) }; }
  return tot;
}
if (cmd === 'check') { const t = check(set); if (out) fs.writeFileSync(out, JSON.stringify(t, null, 1));
  const { perCase, cost, ...head } = t; console.log(JSON.stringify(head)); if (cost) { const { changes, ...c } = cost; console.log('COST ' + JSON.stringify(c)); } }
if (cmd === 'selftest') { Object.assign(P, { compGraph: false, compCheck: true }); const orig = C.CompLabels.prototype.edge;
  C.CompLabels.prototype.edge = function (t, side) { orig.call(this, t, side); this.ep[2 * t + side] = []; }; reset(); run('choke', {});
  console.log('selftest: portals dropped -> mismatches ' + C.compStats.mismatches + ' of ' + C.compStats.checks + (C.compStats.mismatches > 0 ? ' (checker works)' : ' (CHECKER BROKEN)')); }
