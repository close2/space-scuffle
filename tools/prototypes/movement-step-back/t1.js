const { makeWorld, step } = require('./sim.js');
function run(units, orders, ticks, label, opt = {}) {
  const w = makeWorld({ units, orders, ticks }, { steer: 'orca', places: true, ...opt }); let rev = 0, maxoff = 0; const last = units.map(() => null);
  for (let t = 0; t < ticks; t++) { step(w); w.units.forEach((u, i) => { maxoff = Math.max(maxoff, Math.abs(u.y - units[i].y)); if (last[i] && Math.hypot(u.vx, u.vy) > 0.5 && u.vx * last[i][0] + u.vy * last[i][1] < 0) rev++; if (Math.hypot(u.vx, u.vy) > 0.5) last[i] = [u.vx, u.vy]; }); }
  console.log(label, 'rev', rev, 'maxoff', maxoff.toFixed(2), w.units.map((u) => `${u.x.toFixed(2)},${u.y.toFixed(2)}${u.order ? '*' : ''}`).join(' '));
}
const U = (x, y) => ({ slug: 'pulse_bot', owner: 0, g: 'a', x, y });
run([U(30, 32), U(36, 32)], [{ t: 2, who: [0], o: { k: 'move', x: 42, y: 32 } }], 150, 'pass one idle');
run([U(30, 32), U(42, 32)], [{ t: 2, who: [0], o: { k: 'move', x: 42, y: 32 } }, { t: 2, who: [1], o: { k: 'move', x: 30, y: 32 } }], 150, 'head-on pair');
run([U(30, 32), U(36, 26)], [{ t: 2, who: [0], o: { k: 'move', x: 42, y: 32 } }, { t: 2, who: [1], o: { k: 'move', x: 36, y: 38 } }], 150, 'crossing pair');
run([U(30, 32), U(30, 32.85), U(30.85, 32), U(30.85, 32.85)], [{ t: 2, who: [0, 1, 2, 3], o: { k: 'move', x: 42, y: 32 } }], 150, 'four to a point');
