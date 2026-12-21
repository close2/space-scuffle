'use strict';
// node render.js <scenario> '<json params>' <tick,tick,...> <out prefix>   -> PNG snapshots (no dependencies)
const zlib = require('zlib'), fs = require('fs'); const { S } = require('./scenarios.js');
function png(w, h, rgb) {
  const raw = Buffer.alloc((w * 3 + 1) * h); for (let y = 0; y < h; y++) { raw[y * (w * 3 + 1)] = 0; rgb.copy(raw, y * (w * 3 + 1) + 1, y * w * 3, (y + 1) * w * 3); }
  const crcT = []; for (let n = 0; n < 256; n++) { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; crcT[n] = c >>> 0; }
  const crc = (b) => { let c = 0xffffffff; for (const x of b) c = crcT[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (t, d) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([l, td, c]); };
  const ih = Buffer.alloc(13); ih.writeUInt32BE(w, 0); ih.writeUInt32BE(h, 4); ih[8] = 8; ih[9] = 2;
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ih), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
const COL = { move: [60, 140, 255], idle: [150, 150, 150], attack: [240, 70, 60], wait: [240, 190, 40] };
function draw(sim, Z, trails) {
  const g = sim.grid, w = Math.round(g.W * Z), h = Math.round(g.H * Z), buf = Buffer.alloc(w * h * 3, 18);
  const set = (x, y, c) => { if (x < 0 || y < 0 || x >= w || y >= h) return; const i = (y * w + x) * 3; buf[i] = c[0]; buf[i + 1] = c[1]; buf[i + 2] = c[2]; };
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (g.b[g.cell((x + .5) / Z, (y + .5) / Z)]) set(x, y, [70, 62, 50]);
  for (const s of sim.structs) for (let y = Math.round(s.y0 * Z); y < s.y1 * Z; y++) for (let x = Math.round(s.x0 * Z); x < s.x1 * Z; x++) set(x, y, [110, 60, 110]);
  if (trails) for (const t of trails) set(Math.round(t[0] * Z), Math.round(t[1] * Z), [40, 90, 60]);
  for (const u of sim.units) { if (u.dead) continue; const R = u.type.r * Z, cx = u.x * Z, cy = u.y * Z; let c = u.player ? [200, 120, 220] : COL[u.mode]; if (u.hold) c = [255, 255, 255];
    for (let y = Math.floor(cy - R); y <= cy + R; y++) for (let x = Math.floor(cx - R); x <= cx + R; x++) { const d = Math.hypot(x + .5 - cx, y + .5 - cy); if (d <= R) set(x, y, d > R - 1.2 ? [0, 0, 0] : c); }
    if (u.mode === 'move') for (let k = 0; k < R * 1.6; k++) set(Math.round(cx + u.pdx * k), Math.round(cy + u.pdy * k), [255, 255, 255]); }
  return png(w, h, buf);
}
if (require.main === module) {
  const [name, pj, ticks, out, zoom] = process.argv.slice(2); const sc = S[name](JSON.parse(pj || '{}')); const want = ticks.split(',').map(Number); const trails = [];
  for (let t = 1; t <= Math.max(...want); t++) { sc.sim.step(); sc.done(); for (const u of sc.movers) if (!u.dead) trails.push([u.x, u.y]); if (want.includes(t)) { fs.writeFileSync(`${out}-${t}.png`, draw(sc.sim, +(zoom || 14), trails)); } }
}
module.exports = { draw };
