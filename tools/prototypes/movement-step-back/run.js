// node run.js <out dir> <steer: orca|push> <places: 1|0> [runs=20] [scene,...] [json of tunables]
// Writes <out>/<scene>-<run>.csv in the motion-look format (tick,i,g,r,x,y,deg,vx,vy,ox,oy,anim,idle,post,phase).
// node run.js cost <steer> <places>   prints the tick cost of 400 units (200 through 200).
'use strict';
const fs = require('fs');
const { scene, NAMES } = require('./scenes.js');
const { makeWorld, step } = require('./sim.js');
const [out, steer, places, runs = '20', only = '', tun = '{}'] = process.argv.slice(2);
const opt = { steer, places: places === '1', ...JSON.parse(tun) };
if (out === 'cost') {
  const w = makeWorld(scene('big400', 0), opt), ms = [];
  for (let t = 0; t < 500; t++) { const a = process.hrtime.bigint(); step(w); ms.push(Number(process.hrtime.bigint() - a) / 1e6); }
  const warm = ms.slice(20).sort((a, b) => a - b);
  console.log(`400 units ${steer} places=${places}: tick ms median ${warm[240].toFixed(2)} worst ${warm.at(-1).toFixed(2)}; half-plane lines a tick ${Math.round(w.lineOps / 500)}`);
  process.exit(0);
}
fs.mkdirSync(out, { recursive: true });
for (const name of only ? only.split(',') : NAMES) {
  for (let v = 0; v < +runs; v++) {
    const w = makeWorld(scene(name, v), opt), rows = ['tick,i,g,r,x,y,deg,vx,vy,ox,oy,anim,idle,post,phase'];
    for (let t = 0; t < w.sc.ticks; t++) {
      step(w);
      for (const u of w.units) {
        if (u.fixed) continue;
        const own = Math.hypot(u.ox, u.oy) > 0.05;
        rows.push([w.tick, u.id, u.g, u.r, u.x.toFixed(5), u.y.toFixed(5), u.deg.toFixed(2), (u.vx / 25).toFixed(5), (u.vy / 25).toFixed(5),
          (u.ox / 25).toFixed(5), (u.oy / 25).toFixed(5), own ? 'Walk' : 'Idle', u.order ? 0 : 1, 0, u.anchored && u.order && u.order.k === 'attack' ? 'Fire' : 'Ready'].join(','));
      }
    }
    fs.writeFileSync(`${out}/${name}-${v}.csv`, rows.join('\n') + '\n');
  }
}
