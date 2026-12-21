'use strict';
// Acceptance scenarios. Each takes a parameter object (so held-out variants can be drawn from a seed)
// and returns { sim, done(sim) -> bool, max (ticks), check(sim) -> extra metrics }.
(function (root) {
  const { Sim, TYPES: MoveSimTypes } = typeof module !== 'undefined' ? require('./sim.js') : root.MoveSim;
  function rng(seed) { let a = seed >>> 0; return () => { a |= 0; a = a + 0x6D2B79F5 | 0; let t = Math.imul(a ^ a >>> 15, 1 | a); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; }; }
  const block = (sim, type, player, n, x, y, cols, sp, R) => { const out = []; for (let i = 0; i < n; i++) { const c = i % cols, r = Math.floor(i / cols); out.push(sim.add(type, player, x + r * sp + (R ? (R() - .5) * 0.1 : 0), y + (c - (cols - 1) / 2) * sp + (R ? (R() - .5) * 0.1 : 0))); } return out; };
  const allIdle = (us) => us.every(u => u.dead || u.mode !== 'move');
  const S = {};

  // 1. one unit must get past a short line of friends
  S.blocked = (p = {}) => {
    const { n = 3, state = 'idle', off = 0, type = 'runner', gap = 0.8, kind = 'move', angle = 0 } = p;
    const sim = new Sim(40, 30); sim.grid.border(); sim.ready();
    const ca = Math.cos(angle), sa = Math.sin(angle);
    const posts = []; for (let i = 0; i < n; i++) { const t = (i - (n - 1) / 2) * gap + off; posts.push(sim.add(state === 'attack' ? 'rifle' : 'post', 0, 20 - sa * t, 15 + ca * t)); }
    let foe = null;
    if (state === 'hold') sim.order(posts, { kind: 'hold' });
    if (state === 'attack') { foe = sim.add('dummy', 1, 24.5, 15); sim.order(posts, { kind: 'attack', target: foe }); }
    const u = sim.add(type, 0, 9, 15); const goal = { x: 32, y: 15 };
    let tgt = null;
    if (kind === 'attack') { tgt = foe || sim.add('dummy', 1, 30, 15); sim.order([u], { kind: 'attack', target: tgt }); } else sim.order([u], { kind: 'move', ...goal });
    const direct = kind === 'attack' ? Math.hypot(tgt.x - 9, tgt.y - 15) - 1.475 : 23;
    return { sim, max: 500, movers: [u], done: () => kind === 'attack' ? u.mode === 'attack' : u.order.arrived,
      check: () => ({ detour: +(u.m.travel / direct).toFixed(3), postsMoved: +posts.reduce((a, o) => a + o.m.travel, 0).toFixed(3) }) };
  };

  // 2. wide formation into a narrow gap
  S.choke = (p = {}) => {
    const { n = 40, gapW = 2.5, cols = 14, type = 'runner', wallT = 2, len = 2, seed = 1 } = p; const R = rng(seed);
    const sim = new Sim(64, 32); const g = sim.grid; g.border();
    g.rect(32, 0, 32 + len, 16 - gapW / 2); g.rect(32, 16 + gapW / 2, 32 + len, 32); sim.ready();
    const us = block(sim, type, 0, n, 12, 16, cols, 1.1, R);
    sim.order(us, { kind: 'move', x: 52, y: 16 });
    let first = 0, last = 0, wallBefore = 0, wallInside = 0;
    return { sim, max: 1500, movers: us, done: () => { for (const u of us) if (u.wallHit && u.mode === 'move') { if (u.x < 32) wallBefore++; else wallInside++; } const c = us.filter(u => u.x > 32 + len).length; if (c > 0 && !first) first = sim.tick; if (c === n && !last) last = sim.tick; return allIdle(us); },
      check: () => ({ through: us.filter(u => u.x > 32 + len).length + '/' + n, flow: last ? +((n - 1) / ((last - first) / 25)).toFixed(2) : 0, passT: last, wallBefore, wallInside }) };
  };

  // 3. melee surround
  S.surround = (p = {}) => {
    const { n = 100, m = 6, sp = 4.5, type = 'runner', big = 'dummy', seed = 1, mortal = false } = p; const R = rng(seed);
    const sim = new Sim(64, 40); sim.grid.border(); sim.ready();
    const foes = []; for (let i = 0; i < m; i++) { const f = sim.add(big, 1, 40 + (i % 2) * sp + (R() - .5), 20 + (Math.floor(i / 2) - (Math.ceil(m / 2) - 1) / 2) * sp + (R() - .5)); if (mortal) f.hp = 400; foes.push(f); }
    const us = block(sim, type, 0, n, 8, 20, 10, 0.9, R);
    sim.order(us, { kind: 'amove', x: 42, y: 20, noFormation: true });
    const hist = []; let t90 = 0, peak = 0;
    return { sim, max: mortal ? 2500 : 900, movers: us, done: () => { const a = us.filter(u => u.mode === 'attack').length; hist.push(a); if (a > peak) peak = a; return mortal ? foes.every(f => f.dead) : false; },
      check: () => { const fin = hist[hist.length - 1]; const t = hist.findIndex(a => a >= 0.9 * peak); const mv = us.filter(u => u.mode === 'move').length;
        const firstHit = hist.findIndex(a => a > 0);
        return { attacking: fin, peak, t90: t, firstContact: firstHit, fillSecs: +((t - firstHit) / 25).toFixed(1), stillMoving: mv, waiting: us.filter(u => u.mode === 'wait').length, dead: foes.filter(f => f.dead).length }; } };
  };

  // 4. firing line with a holding friend in the way
  S.firing = (p = {}) => {
    const { n = 30, type = 'rifle', foesN = 8, seed = 1 } = p; const R = rng(seed);
    const sim = new Sim(64, 40); sim.grid.border(); sim.ready();
    const foes = []; for (let i = 0; i < foesN; i++) foes.push(sim.add('dummy', 1, 46, 20 + (i - (foesN - 1) / 2) * 2.4));
    const holder = sim.add('post', 0, 30, 20); sim.order([holder], { kind: 'hold' }); const hx = holder.x, hy = holder.y;
    const us = block(sim, type, 0, n, 8, 20, 5, 0.9, R);
    sim.order(us, { kind: 'amove', x: 46, y: 20, noFormation: true });
    return { sim, max: 700, movers: us, done: () => false,
      check: () => ({ attacking: us.filter(u => u.mode === 'attack').length + '/' + n, pushedOut: us.reduce((a, u) => a + u.m.pushedOut, 0), holdMoved: +Math.hypot(holder.x - hx, holder.y - hy).toFixed(4), stillMoving: us.filter(u => u.mode === 'move').length }) };
  };

  // 5. two friendly groups meeting head-on or crossing
  S.headon = (p = {}) => {
    const { n = 20, cross = false, type = 'runner', typeB = type, seed = 1, cols = 5 } = p; const R = rng(seed);
    const sim = new Sim(60, 40); sim.grid.border(); sim.ready();
    const A = block(sim, type, 0, n, 12, 20, cols, 1.0, R);
    const B = cross ? A.map((_, i) => sim.add(typeB, 0, 30 + (i % cols - (cols - 1) / 2) + (R() - .5) * .1, 4 + Math.floor(i / cols) + (R() - .5) * .1)) : block(sim, typeB, 0, n, 45, 20, cols, 1.0, R);
    sim.order(A, { kind: 'move', x: 48, y: 20 }); sim.order(B, cross ? { kind: 'move', x: 30, y: 36 } : { kind: 'move', x: 14, y: 20 });
    const us = A.concat(B);
    return { sim, max: 900, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + us.length }) };
  };

  // 6. target on a cliff that cannot be reached into range
  S.unreach = (p = {}) => {
    const { type = 'runner', ty = 20 } = p;
    const sim = new Sim(60, 40); const g = sim.grid; g.border();
    g.rect(34, 10, 36, 30); g.rect(34, 10, 56, 12); g.rect(34, 28, 56, 30); g.rect(54, 10, 56, 30); // closed box
    g.rect(20, 14, 22, 26); // a wall on the way
    sim.ready();
    const T = sim.add('dummy', 1, 45, ty); const u = sim.add(type, 0, 8, 20);
    sim.order([u], { kind: 'attack', target: T });
    let stillAt = 0, sx = 0, sy = 0;
    return { sim, max: 700, movers: [u], done: () => { if (u.mode !== 'move') { if (!stillAt) { stillAt = sim.tick; sx = u.x; sy = u.y; } } else stillAt = 0; return false; },
      check: () => ({ mode: u.mode, restedAt: stillAt, distToTarget: +Math.hypot(u.x - T.x, u.y - T.y).toFixed(2), bestPossible: +(45 - 34 + 0.375 + 0.0).toFixed(2), driftAfterRest: +Math.hypot(u.x - sx, u.y - sy).toFixed(4) }) };
  };

  // 7. unseen structure closes the near gap
  S.fog = (p = {}) => {
    const { sight = 9, n = 1, type = 'runner', seed = 1 } = p; const R = rng(seed);
    const sim = new Sim(64, 40); const g = sim.grid; g.border();
    g.rect(32, 0, 34, 14); g.rect(32, 17, 34, 31); g.rect(32, 34, 34, 40); // gaps at y 14..17 and 31..34
    sim.ready(); sim.sight = sight;
    sim.addStruct(32, 14, 34, 17, [1]); // player 1 knows, player 0 does not
    const us = block(sim, type, 0, n, 8, 15.5, Math.min(n, 4), 1.0, R);
    sim.order(us, { kind: 'move', x: 50, y: 15.5 });
    let frozen = 0;
    return { sim, max: 1200, movers: us, done: () => { for (const u of us) if (u.mode === 'move' && Math.hypot(u.ax, u.ay) < 0.3) frozen++; return allIdle(us); },
      check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n, revealTick: (sim.log.find(l => l[1] === 'reveal') || [0])[0], frozenTicks: frozen }) };
  };

  // scale test: 400 units, wide choke, also used for the cost model
  S.crowd400 = (p = {}) => {
    const { n = 400, gapW = 6, seed = 1 } = p; const R = rng(seed);
    const sim = new Sim(96, 48); const g = sim.grid; g.border(); g.rect(48, 0, 51, 24 - gapW / 2); g.rect(48, 24 + gapW / 2, 51, 48); sim.ready();
    const us = block(sim, 'runner', 0, n, 8, 24, 25, 0.95, R);
    sim.order(us, { kind: 'move', x: 75, y: 24 });
    return { sim, max: 2500, movers: us, done: () => allIdle(us), check: () => ({ through: us.filter(u => u.x > 51).length + '/' + n }) };
  };

  // ------------------------------------------------------------------ extra adversarial situations
  const open = (W, H) => { const sim = new Sim(W, H); sim.grid.border(); return sim; };
  // U-shaped pocket of holding friends opening towards the mover; goal behind the pocket
  S.t_pocket = (p = {}) => { const { depth = 4, width = 5, type = 'runner', state = 'hold' } = p; const sim = open(50, 30); sim.ready(); const hs = [];
    for (let y = -width / 2; y <= width / 2 + 1e-9; y += 0.76) hs.push(sim.add('post', 0, 26, 15 + y));
    for (let x = 0.76; x <= depth; x += 0.76) { hs.push(sim.add('post', 0, 26 - x, 15 - width / 2)); hs.push(sim.add('post', 0, 26 - x, 15 + width / 2)); }
    if (state === 'hold') sim.order(hs, { kind: 'hold' }); const hp = hs.map(h => [h.x, h.y]);
    const u = sim.add(type, 0, 8, 15); sim.order([u], { kind: 'move', x: 40, y: 15 });
    return { sim, max: 900, movers: [u], done: () => u.order.arrived, check: () => ({ arrived: !!u.order.arrived, detour: +(u.m.travel / 32).toFixed(2), traps: u.m.traps || 0, holdMoved: +hs.reduce((a, h, i) => a + Math.hypot(h.x - hp[i][0], h.y - hp[i][1]), 0).toFixed(3) }) }; };
  // corridor completely plugged by holding friends: no way exists -> must stand calmly
  S.t_plug = (p = {}) => { const { n = 6 } = p; const sim = open(50, 30); sim.grid.rect(20, 0, 30, 13); sim.grid.rect(20, 17, 30, 30); sim.ready(); const hs = [];
    for (let y = 13.375; y < 17; y += 0.75) hs.push(sim.add('post', 0, 25, y)); sim.order(hs, { kind: 'hold' });
    const us = block(sim, 'runner', 0, n, 8, 15, 3, 1.0); sim.order(us, { kind: 'move', x: 42, y: 15 }); let late = 0, lateRev = 0, r0 = 0;
    return { sim, max: 900, movers: us, done: () => { if (sim.tick === 400) r0 = us.reduce((a, u) => a + u.m.rev, 0); if (sim.tick > 400) for (const u of us) late += Math.hypot(u.ax, u.ay) / 25; if (sim.tick === 900) lateRev = us.reduce((a, u) => a + u.m.rev, 0) - r0; return false; },
      check: () => ({ passed: us.filter(u => u.x > 30).length, travelAfter16s: +late.toFixed(2), revAfter16s: lateRev, waiting: us.filter(u => u.mode !== 'move').length + '/' + n }) }; };
  // two friendly groups meeting inside a corridor
  S.t_corridor = (p = {}) => { const { n = 12, w = 3, len = 16, type = 'runner' } = p; const sim = open(64, 30); sim.grid.rect(32 - len / 2, 0, 32 + len / 2, 15 - w / 2); sim.grid.rect(32 - len / 2, 15 + w / 2, 32 + len / 2, 30); sim.ready();
    const A = block(sim, type, 0, n, 10, 15, 3, 1.0), B = block(sim, type, 0, n, 50, 15, 3, 1.0); sim.order(A, { kind: 'move', x: 54, y: 15 }); sim.order(B, { kind: 'move', x: 10, y: 15 }); const us = A.concat(B);
    return { sim, max: 1500, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + us.length }) }; };
  // an idle friend dozing in a one-unit-wide corridor
  S.t_sleeper = (p = {}) => { const { w = 1.0, k = 2 } = p; const sim = open(50, 30); sim.grid.rect(18, 0, 32, 15 - w / 2); sim.grid.rect(18, 15 + w / 2, 32, 30); sim.ready();
    const sl = []; for (let i = 0; i < k; i++) sl.push(sim.add('post', 0, 23 + i * 3, 15)); const us = block(sim, 'runner', 0, 5, 6, 15, 1, 1.0); sim.order(us, { kind: 'move', x: 42, y: 15 });
    return { sim, max: 900, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/5', sleepersOut: sl.filter(o => o.x > 32 || o.x < 18).length + '/' + k }) }; };
  // melee crowd chasing targets that walk away
  S.t_chase = (p = {}) => { const { n = 40, m = 3, speed = 1.5 } = p; const sim = open(90, 40); sim.ready(); const R = rng(5);
    const foes = []; for (let i = 0; i < m; i++) foes.push(sim.add('slow', 1, 30, 14 + i * 6)); const us = block(sim, 'runner', 0, n, 8, 20, 8, 0.9, R);
    sim.order(foes, { kind: 'move', x: 80, y: 20, noFormation: true }); sim.order(us, { kind: 'amove', x: 80, y: 20, noFormation: true }); const hist = [];
    return { sim, max: 700, movers: us, done: () => { hist.push(us.filter(u => u.mode === 'attack').length); return false; }, check: () => ({ attackingAvgLast10s: +(hist.slice(-250).reduce((a, b) => a + b, 0) / 250).toFixed(1), foeProgress: +(foes[0].x - 30).toFixed(1) }) }; };
  // gap that fits small units but not big ones; big ones must take the long way
  S.t_mixed = (p = {}) => { const { gap = 1.4, big = 'brute' } = p; const sim = open(64, 40); sim.grid.rect(30, 0, 33, 20 - gap / 2); sim.grid.rect(30, 20 + gap / 2, 33, 33); sim.ready(); // gap (default 1.4) at y=20, open passage y 33..40; P-2: `big` may have a terrain radius below its collision radius
    const sm = block(sim, 'runner', 0, 10, 10, 20, 5, 1.0), bg = block(sim, big, 0, 4, 15, 20, 2, 2.2); const us = sm.concat(bg); sim.order(us, { kind: 'move', x: 50, y: 20, noFormation: true });
    return { sim, max: 1200, movers: us, done: () => allIdle(us), check: () => ({ small: sm.filter(u => u.order.arrived).length + '/10', big: bg.filter(u => u.order.arrived).length + '/4', bigWentAround: bg.filter(u => u.m.travel > 44).length }) }; };
  // structure dropped onto the route mid-march (seen immediately)
  // P-2 (plan Amendment 11 (b) item 5): Follow and Patrol composed from existing orders (information, no new algorithm)
  S.p2_follow = (p = {}) => { const { n = 6, type = 'runner', lead = 'slow' } = p; const sim = open(70, 40); sim.grid.rect(30, 0, 33, 18.5); sim.grid.rect(30, 21.5, 33, 40); sim.ready(); // a 3-wide gap at x 30..33
    const L = sim.add(lead, 0, 14, 20), fs = block(sim, type, 0, n, 6, 20, 3, 1.0), legs = [[24, 26], [44, 20], [58, 30]]; let leg = 0; for (const f of fs) sim.order([f], { kind: 'follow', target: L }); sim.order([L], { kind: 'move', x: legs[0][0], y: legs[0][1] });
    const restAll = () => fs.every(f => f.order.kind === 'follow' && f.order.rest);
    return { sim, max: 2000, movers: fs, done: () => { if (L.order.arrived && leg < legs.length - 1) { leg++; sim.order([L], { kind: 'move', x: legs[leg][0], y: legs[leg][1] }); } return leg === legs.length - 1 && L.order.arrived && restAll(); },
      check: () => ({ legs: leg + 1 + '/' + legs.length, resting: fs.filter(f => f.order.rest).length + '/' + n, farthest: +Math.max(...fs.map(f => Math.hypot(f.x - L.x, f.y - L.y))).toFixed(2) }) }; };
  S.p2_patrol = (p = {}) => { const { n = 12, type = 'runner', legsWanted = 4 } = p; const sim = open(64, 40); sim.grid.rect(30, 0, 33, 18.5); sim.grid.rect(30, 21.5, 33, 40); sim.ready();
    const us = block(sim, type, 0, n, 10, 20, 4, 1.0), ends = [[52, 20], [12, 20]]; let legs = 0; sim.order(us, { kind: 'move', x: ends[0][0], y: ends[0][1] });
    return { sim, max: 3000, movers: us, done: () => { if (allIdle(us)) { legs++; if (legs < legsWanted) sim.order(us, { kind: 'move', x: ends[legs % 2][0], y: ends[legs % 2][1] }); } return legs >= legsWanted; },
      check: () => ({ legs: legs + '/' + legsWanted }) }; };
  S.t_drop = (p = {}) => { const { n = 20 } = p; const sim = open(64, 40); sim.grid.rect(30, 0, 33, 17); sim.grid.rect(30, 23, 33, 31); sim.grid.rect(30, 35, 33, 40); sim.ready();
    const us = block(sim, 'runner', 0, n, 8, 20, 5, 1.0); sim.order(us, { kind: 'move', x: 52, y: 20 }); let froze = 0;
    return { sim, max: 1200, movers: us, done: () => { if (sim.tick === 95) sim.addStruct(30, 17, 33, 23, [0, 1]); for (const u of us) if (u.mode === 'move' && Math.hypot(u.ax, u.ay) < 0.3) froze++; return allIdle(us); }, check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n, frozenTicks: froze }) }; };
  // order spam: the same group is re-ordered every 8 ticks to alternating points, then left alone
  S.t_spam = (p = {}) => { const { n = 30 } = p; const sim = open(60, 40); sim.ready(); const us = block(sim, 'runner', 0, n, 10, 20, 6, 1.0);
    return { sim, max: 900, movers: us, done: () => { if (sim.tick <= 200 && sim.tick % 8 === 1) sim.order(us, { kind: 'move', x: 40, y: (sim.tick % 16 === 1) ? 12 : 28 }); return sim.tick > 210 && allIdle(us); }, check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n }) }; };
  // two enemy groups marching through each other (no weapons): they may not push each other at all
  S.t_enemies = (p = {}) => { const { n = 16 } = p; const sim = open(60, 40); sim.ready(); const A = block(sim, 'post', 0, n, 12, 20, 4, 1.0), B = block(sim, 'post', 1, n, 45, 20, 4, 1.0);
    sim.order(A, { kind: 'move', x: 48, y: 20 }); sim.order(B, { kind: 'move', x: 14, y: 20 }); const us = A.concat(B);
    return { sim, max: 1200, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + us.length }) }; };
  // holding friend standing in the middle of a choke: only single-file gaps remain either side
  S.t_holdchoke = (p = {}) => { const { n = 24, gapW = 2.6 } = p; const sim = open(64, 32); sim.grid.rect(32, 0, 34, 16 - gapW / 2); sim.grid.rect(32, 16 + gapW / 2, 34, 32); sim.ready();
    const h = sim.add('post', 0, 33, 16); sim.order([h], { kind: 'hold' }); const us = block(sim, 'runner', 0, n, 12, 16, 8, 1.1); sim.order(us, { kind: 'move', x: 52, y: 16 });
    let t50 = 0; return { sim, max: 3000, movers: us, done: () => { const c = us.filter(u => u.x > 34).length; if (!t50 && c >= n / 2) t50 = sim.tick; return us.every(u => u.order.arrived); }, check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n, halfThroughTick: t50, holdMoved: +Math.hypot(h.x - 33, h.y - 16).toFixed(4) }) }; };
  // goal inside solid rock: group must settle at the nearest reachable ground
  S.t_rockgoal = (p = {}) => { const { n = 16 } = p; const sim = open(60, 40); sim.grid.rect(36, 12, 48, 28); sim.ready(); const us = block(sim, 'runner', 0, n, 10, 20, 4, 1.0); sim.order(us, { kind: 'move', x: 42, y: 20 });
    return { sim, max: 900, movers: us, done: () => allIdle(us), check: () => ({ settled: us.filter(u => u.mode !== 'move').length + '/' + n, meanDistToRock: +(us.reduce((a, u) => a + Math.max(0, 36 - u.x), 0) / n).toFixed(2) }) }; };
  // big round rock in the middle of a marching crowd
  S.t_rock = (p = {}) => { const { n = 60 } = p; const sim = open(70, 40); sim.grid.circle(35, 20, 4); sim.ready(); const us = block(sim, 'runner', 0, n, 8, 20, 10, 1.0); sim.order(us, { kind: 'move', x: 58, y: 20 });
    return { sim, max: 900, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + n }) }; };
  // fast units overtaking a slow column in a corridor
  S.t_overtake = (p = {}) => { const sim = open(80, 30); sim.grid.rect(20, 0, 60, 12.5); sim.grid.rect(20, 17.5, 60, 30); sim.ready(); const sl = block(sim, 'slow', 0, 6, 16, 15, 2, 1.5), fa = block(sim, 'runner', 0, 12, 5, 15, 3, 1.0);
    sim.order(sl, { kind: 'move', x: 72, y: 15 }); sim.order(fa, { kind: 'move', x: 72, y: 22 }); const us = sl.concat(fa); let tf = 0;
    return { sim, max: 1500, movers: us, done: () => { if (!tf && fa.every(u => u.order.arrived)) tf = sim.tick; return allIdle(us); }, check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/18', fastDoneTick: tf, freeRunTicks: Math.round(67 / 4.13 * 25) }) }; };
  // overtaking is only possible if the big slow units are pushed aside: two abreast leave 0.5 either side in a 3.6-wide corridor
  S.t_overtake_push = (p = {}) => { const { w = 3.6, n = 12, big = 6 } = p; const sim = open(80, 30); sim.grid.rect(20, 0, 60, 15 - w / 2); sim.grid.rect(20, 15 + w / 2, 60, 30); sim.ready();
    const sl = block(sim, 'slow', 0, big, 16, 15, 2, 1.3), fa = block(sim, 'runner', 0, n, 5, 15, 3, 1.0);
    sim.order(sl, { kind: 'move', x: 72, y: 15 }); sim.order(fa, { kind: 'move', x: 72, y: 22 }); const us = sl.concat(fa); let tf = 0, ts = 0, passedIn = 0; const ahead = new Set();
    return { sim, max: 2000, movers: us, done: () => { if (!tf && fa.every(u => u.order.arrived)) tf = sim.tick; if (!ts && sl.every(u => u.order.arrived)) ts = sim.tick;
        const lead = Math.max(...sl.map(u => u.x)); for (const u of fa) if (!ahead.has(u) && u.x > lead + 0.5 && lead < 60) { ahead.add(u); passedIn++; } return allIdle(us); },
      check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + us.length, fastPassedInsideCorridor: passedIn + '/' + n, fastDoneTick: tf, fastFreeRunTicks: Math.round(67 / 4.13 * 25), slowDoneTick: ts, slowFreeRunTicks: Math.round(54 / 2.25 * 25) }) }; };
  // two groups crossing diagonally: top-left -> bottom-right and bottom-left -> top-right
  S.t_xcross = (p = {}) => { const { n = 20, cols = 4, type = 'runner', typeB = type } = p; const sim = open(60, 40); sim.ready();
    const { tight = false } = p, spA = tight ? 1.0 : Math.max(1.0, 2.2 * MoveSimTypes[type].r), spB = tight ? 1.0 : Math.max(1.0, 2.2 * MoveSimTypes[typeB].r);
    const A = block(sim, type, 0, n, 8, 7, cols, spA), B = block(sim, typeB, 0, n, 8, 33, cols, spB);
    sim.order(A, { kind: 'move', x: 50, y: 33 }); sim.order(B, { kind: 'move', x: 50, y: 7 }); const us = A.concat(B); const sp = sim.units[0].type.speed, vB = B[0].type.speed;
    return { sim, max: 1500, movers: us, done: () => allIdle(us), check: () => ({ arrived: us.filter(u => u.order.arrived).length + '/' + us.length, freeRunTicks: Math.round(Math.hypot(42, 26) / Math.min(sp, vB) * 25), meanPathRatio: +(us.reduce((a, u) => a + u.m.travel, 0) / us.length / Math.hypot(42, 26)).toFixed(3) }) }; };

  const api = { S, rng };
  if (typeof module !== 'undefined' && module.exports) require('./bigmap.js').register(S, Sim, rng); // P-1 large-map scenes (Node only: they read the map file)
  if (typeof module !== 'undefined' && module.exports) module.exports = api; else root.MoveScen = api;
})(typeof window !== 'undefined' ? window : globalThis);
