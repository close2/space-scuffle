// node dbg.js <scene> <variant> <steer> <places> <tick,...>   prints unfinished units at the given ticks
const { scene } = require('./scenes.js'); const { makeWorld, step } = require('./sim.js');
const [n, v, steer, pl, ts, tun = '{}'] = process.argv.slice(2); const w = makeWorld(scene(n, +v), { steer, places: pl === '1', ...JSON.parse(tun) });
const at = ts.split(',').map(Number);
for (let t = 1; t <= Math.max(...at); t++) { step(w); if (at.includes(t)) { console.log('tick', t);
  for (const u of w.units) { if (u.fixed) continue; const q = u.place || (u.order ? null : u.home); const d = q ? Math.hypot(q.x - u.x, q.y - u.y) : -1;
    if (d > 0.02 || (u.order && !u.anchored)) console.log(` ${u.id}${u.g} at ${u.x.toFixed(2)},${u.y.toFixed(2)} v ${u.vx.toFixed(2)},${u.vy.toFixed(2)} own ${u.ox.toFixed(2)},${u.oy.toFixed(2)} ${u.order ? u.order.k : 'idle'} to ${q ? q.x.toFixed(2) + ',' + q.y.toFixed(2) : '-'} d ${d.toFixed(2)}`); } } }
