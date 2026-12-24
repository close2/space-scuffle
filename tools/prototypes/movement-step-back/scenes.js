// The motion-look scenes (2026-12-23), same start places as the Rust recorder: the same generator, the same call order.
// Units: world units, ticks of 1/25 s. Not authoritative; see README.md.
'use strict';
const M64 = (1n << 64n) - 1n;
class Rng {
  constructor(variant) { this.s = ((BigInt(variant) * 0x9E3779B97F4A7C15n) & M64) ^ 77n; }
  f() {
    this.s = (this.s * 6364136223846793005n + 1442695040888963407n) & M64;
    return Number(this.s >> 33n) / 2147483648 * 2 - 1;
  }
}
// radius, speed (world units a second), weapon range; SC2 5.0.14 values of the unit each one stands for.
const KIND = {
  pulse_bot: { r: 0.375, speed: 3.15, range: 5 },
  welder_drone: { r: 0.375, speed: 3.94, range: 0.1 },
  razor_mantis: { r: 0.375, speed: 4.13, range: 0.1 },
  railgun_crawler: { r: 0.875, speed: 3.15, range: 7 },
  psi_grey: { r: 0.5, speed: 3.15, range: 0.1 },
  rhino_beetle: { r: 0.5, speed: 3.15, range: 4 },
  napalm_brawler: { r: 0.625, speed: 3.15, range: 2 },
  void_goliath: { r: 0.75, speed: 3.15, range: 6 },
  wall: { r: 0.5, speed: 0, range: 0 },
};
const NAMES = ['small25', 'large25', 'cross', 'headon', 'twoturn', 'stop', 'rally', 'melee_open', 'melee_corridor',
  'mantis_open', 'ring_short', 'ring_long'];

function scene(name, variant) {
  const s = { units: [], orders: [], ticks: 0 };
  const r = new Rng(variant);
  for (let k = 0; k < 4; k++) r.f();
  const on = variant > 0 ? 1 : 0, j = 0.04 * on, dy = 1.2 * on * r.f();
  const unit = (slug, owner, g, x, y) => { s.units.push({ slug, owner, g, x, y }); return s.units.length - 1; };
  const block = (slug, owner, g, c, n, cx, cy, gap) => {
    const p = 2 * KIND[slug].r + gap, ids = [];
    for (let a = 0; a < c; a++) for (let b = 0; b < n; b++) {
      const x = cx + (a - (c - 1) / 2) * p + r.f() * j, y = cy + (b - (n - 1) / 2) * p + r.f() * j;
      ids.push(unit(slug, owner, g, x, y));
    }
    return ids;
  };
  const move = (t, who, x, y) => s.orders.push({ t, who, o: { k: 'move', x, y } });
  if (name === 'small25' || name === 'large25') {
    block(name === 'small25' ? 'pulse_bot' : 'railgun_crawler', 0, 'i', 5, 5, 44, 32, 0.1);
    move(10, block('pulse_bot', 0, 'm', 2, 4, 31, 32 + dy, 0.1), 60, 32 - dy); s.ticks = 480;
  } else if (name === 'cross') {
    const a = block('pulse_bot', 0, 'a', 3, 4, 33, 32 + dy, 0.1), b = block('pulse_bot', 0, 'b', 4, 3, 44, 21, 0.1);
    move(10, a, 56, 32 + dy); move(10, b, 44, 44); s.ticks = 330;
  } else if (name === 'headon') {
    const a = block('pulse_bot', 0, 'a', 3, 4, 33, 32 + dy, 0.1), b = block('pulse_bot', 0, 'b', 3, 4, 55, 32, 0.1);
    move(10, a, 56, 32 + dy); move(10, b, 32, 32); s.ticks = 330;
  } else if (name === 'twoturn') {
    block('pulse_bot', 0, 'i', 6, 6, 44, 32, 0.1);
    const a = block('pulse_bot', 0, 'm', 2, 4, 32, 32 + dy, 0.1), b = block('pulse_bot', 0, 'n', 4, 2, 44, 20, 0.1);
    move(10, a, 60, 32); move(70, b, 44, 46); s.ticks = 560;
  } else if (name === 'stop') {
    block('pulse_bot', 0, 'i', 6, 6, 44, 32, 0.1);
    move(10, block('pulse_bot', 0, 'm', 2, 4, 32, 32 + dy, 0.1), 44, 32); s.ticks = 500;
  } else if (name === 'rally') {
    const px = 22, py = 30 + dy;
    for (let k = 0; k < 20; k++) {
      const worker = k % 4 === 3;
      const x = 33 + (k % 5) + r.f() * j, y = 20 + Math.floor(k / 5) + r.f() * j;
      const i = unit(worker ? 'welder_drone' : 'pulse_bot', 0, worker ? 'w' : 'i', x, y);
      move(10 + 25 * k, [i], px, py);
      // The Rust scene sends the worker to a mineral; here it is a move to that mineral's place.
      if (worker) move(10 + 25 * k + 200, [i], 5, 24.5 + Math.floor(k / 4));
    }
    s.ticks = 800;
  } else if (name.startsWith('melee') || name === 'mantis_open') {
    const slug = name === 'mantis_open' ? 'razor_mantis' : 'psi_grey';
    const hall = name === 'melee_corridor', ty = hall ? 32.5 : 32;
    const g = hall ? block(slug, 0, 'm', 10, 2, 28, ty, 0.1) : block(slug, 0, 'm', 4, 5, 32, 32 + dy, 0.1);
    const t = unit('void_goliath', 1, 't', 50 + on * r.f(), ty);
    s.orders.push({ t: 5, who: [t], o: { k: 'hold' } }); s.orders.push({ t: 10, who: g, o: { k: 'attack', target: t } });
    if (hall) { // walls of the corridor map as rows of fixed discs: free between y 31 and 34, x 36 to 62
      for (let x = 36; x <= 62; x += 0.5) { unit('wall', 9, '#', x, 30.5); unit('wall', 9, '#', x, 34.5); }
      for (let y = 26.5; y < 30.5; y += 0.5) { unit('wall', 9, '#', 36, y); unit('wall', 9, '#', 36, 65 - y); }
    }
    s.ticks = 520;
  } else if (name === 'ring_short' || name === 'ring_long') {
    const g = name === 'ring_short' ? block('napalm_brawler', 0, 'm', 4, 7, 31, 32 + dy, 0.1)
      : block('rhino_beetle', 0, 'm', 6, 8, 31, 32 + dy, 0.1);
    const t = unit('void_goliath', 1, 't', 47, 32);
    s.orders.push({ t: 5, who: [t], o: { k: 'hold' } }); s.orders.push({ t: 10, who: g, o: { k: 'attack', target: t } });
    s.ticks = 700;
  } else if (name === 'big400') { // cost only: 200 against 200 through each other, each to one point
    const a = block('pulse_bot', 0, 'a', 10, 20, 30, 40, 0.1), b = block('pulse_bot', 0, 'b', 10, 20, 60, 40, 0.1);
    move(10, a, 62, 40); move(10, b, 28, 40); s.ticks = 500;
  } else throw new Error('no scene ' + name);
  return s;
}
module.exports = { scene, KIND, NAMES };
