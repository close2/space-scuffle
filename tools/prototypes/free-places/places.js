'use strict';
// Free places: the stopping places of a group whose goal is already held by resting friends.
//
// pick(members, target, holders, grid, opt) -> [{x, y}] in member order, or null when too few places exist.
//   members: [{ id, x, y, r, tr }]   position, body radius, terrain radius
//   target:  { x, y }                the commanded point
//   holders: [{ x, y, r }]           the places friends hold: where a resting friend stands (or the place it will walk
//                                    back to), and the stopping place of a friend that is on its way to one
//   grid:    { wdAt(x, y), los(x0, y0, x1, y1, r) }   wall distance and a swept-disc test
//   opt:     { bias, fit }
//
// The places are the points of the hexagonal lattice fixed to the commanded point, the lattice the group spots of
// ../movement/sim.js `spots()` already use. A point is free when it is clear of walls and no holder's body would
// touch a body standing on it. A unit walks straight to its place, and a resting friend in its way would have to step
// aside; so the free points in the shadow of a holder, seen from where the group comes from, are given out only when no
// other is left (a gap that friends wall in stays empty, nobody is sent round to the back). The others are taken in the
// order of
//     |p - target| - bias * (p - target) . u        u = unit vector from the target to the group's centre,
// the nearest first, those towards the group before those beside the crowd: with bias 1/2 the crowd grows on the side
// the group comes from about as far as it grows wide.
function pick(members, target, holders, grid, opt = {}) {
  const bias = opt.bias === undefined ? 0.5 : opt.bias, fit = opt.fit === undefined ? 1 : opt.fit, n = members.length;
  let rm = 0, rt = 0, cx = 0, cy = 0;
  for (const u of members) { rm = Math.max(rm, u.r); rt = Math.max(rt, u.tr); cx += u.x / n; cy += u.y / n; }
  const sp = 2 * rm * 1.1, row = sp * 0.866;
  // The patch: as wide as the crowd round the point (the holders that follow one another outwards with less than two
  // places between them) and the group's own places beyond it.
  const byDistance = holders.map((h) => [Math.hypot(h.x - target.x, h.y - target.y), h]).sort((a, b) => a[0] - b[0]);
  let crowd = 0; const near = [];
  for (const [d, h] of byDistance) { if (d - h.r - crowd > 2 * sp) break; crowd = Math.max(crowd, d + h.r); near.push(h); }
  const span = Math.ceil(crowd / row) + Math.ceil(Math.sqrt(n)) + 3;
  const side = 2 * span + 1, at = (i, j) => (j + span) * side + (i + span);
  const px = (i, j) => target.x + (i + (j & 1) * 0.5) * sp, py = (j) => target.y + j * row;
  const blocked = new Uint8Array(side * side);
  for (let j = -span; j <= span; j++) for (let i = -span; i <= span; i++) if (!(grid.wdAt(px(i, j), py(j)) > rt + 0.1)) blocked[at(i, j)] = 1;
  for (const h of near) { // stamp the lattice points a holder's body reaches
    const reach = (h.r + rm) * fit, j0 = Math.floor((h.y - reach - target.y) / row), j1 = Math.ceil((h.y + reach - target.y) / row);
    for (let j = Math.max(j0, -span); j <= Math.min(j1, span); j++) {
      const i0 = Math.floor((h.x - reach - target.x) / sp) - 1, i1 = Math.ceil((h.x + reach - target.x) / sp);
      for (let i = Math.max(i0, -span); i <= Math.min(i1, span); i++) if (Math.hypot(px(i, j) - h.x, py(j) - h.y) < reach - 1e-9) blocked[at(i, j)] = 1;
    }
  }
  let ux = cx - target.x, uy = cy - target.y; const ul = Math.hypot(ux, uy); if (ul > 1e-9) { ux /= ul; uy /= ul; } else { ux = 0; uy = 0; }
  // The shadow of every holder: the points behind it, seen from the group, that a straight walk reaches only through it.
  const open = new Uint8Array(side * side).fill(1), margin = opt.margin === undefined ? 0.02 : opt.margin;
  if (ul > 1e-9 && !opt.noShadow) for (let j = -span; j <= span; j++) for (let i = -span; i <= span; i++) {
    const x = px(i, j), y = py(j);
    for (const h of near) { const dx = x - h.x, dy = y - h.y; if (dx * ux + dy * uy < 0 && Math.abs(ux * dy - uy * dx) < h.r + rm + margin) { open[at(i, j)] = 0; break; } }
  }
  const cand = [];
  for (let j = -span; j <= span; j++) for (let i = -span; i <= span; i++) {
    const k = at(i, j); if (blocked[k]) continue;
    const dx = px(i, j) - target.x, dy = py(j) - target.y;
    cand.push([open[k] ? 0 : 1, Math.hypot(dx, dy) - bias * (dx * ux + dy * uy), px(i, j), py(j)]);
  }
  cand.sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2] || a[3] - b[3]);
  const pts = [];
  for (const c of cand) { if (pts.length >= n) break; if (grid.los(target.x, target.y, c[2], c[3], rt)) pts.push({ x: c[2], y: c[3], inShadow: c[0] === 1 }); }
  if (pts.length < n) return null;
  // The match of ../movement/sim.js `spots()`: columns across the direction of travel, far side filled first.
  const dx = ul > 1e-9 ? -ux : 1, dy = ul > 1e-9 ? -uy : 0;
  const lat = (p) => -(p.x - target.x) * dy + (p.y - target.y) * dx, alo = (p) => (p.x - target.x) * dx + (p.y - target.y) * dy;
  const U = members.slice().sort((a, b) => lat(a) - lat(b) || a.id - b.id), S = pts.sort((a, b) => lat(a) - lat(b) || alo(a) - alo(b));
  const cols = Math.max(1, Math.round(Math.sqrt(n))), per = Math.ceil(n / cols), out = new Map();
  for (let c = 0; c * per < n; c++) {
    const uu = U.slice(c * per, (c + 1) * per).sort((a, b) => alo(b) - alo(a) || a.id - b.id), ss = S.slice(c * per, (c + 1) * per).sort((a, b) => alo(b) - alo(a));
    uu.forEach((u, k) => out.set(u.id, ss[k]));
  }
  pick.last = { nodes: side * side, holders: near.length };
  return members.map((u) => out.get(u.id));
}
// Whether a body of radius r standing on (x, y) would touch a holder's body.
function held(x, y, r, holders, fit = 1) {
  for (const h of holders) if (Math.hypot(h.x - x, h.y - y) < (h.r + r) * fit - 1e-9) return true;
  return false;
}
module.exports = { pick, held };
