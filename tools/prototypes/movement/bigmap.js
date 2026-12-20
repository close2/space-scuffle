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
