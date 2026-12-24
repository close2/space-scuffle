"""One set of measures for every algorithm, from per-tick places only (no hull heading, no clip).
python3 metrics.py <label>=<dir> ... [scene,...]   prints median/max over the runs of each scene in each directory.
  zig    path zigzags: a step turns 30 degrees or more and back within 3 ticks (steps over 0.02), all units of a run
  zigU   units with two or more of them
  rev    steps against the step before within half a second (motion-look's reversal)
  b3     units that set off three or more separate times
  rest   last tick on which any unit moves more than 0.01
  after  ticks from the last unit ending its order to rest (move scenes)
  push   farthest a unit is displaced without walking (sum of |step - own step|), worst unit, world units
  off    worst unit's distance from its straight line (cross, headon); far/end: idle units' worst distance from their start,
         at the worst moment; end: the idle unit that ends
         farthest from any place the block had at the start (who stands on which place is not counted); asp: length to width of the idle crowd at the end (rally)
  fire   units that have struck by the end; roam: units that walk over 0.5 in the last 100 ticks; first: median first strike
"""
import csv, sys, glob, os, math, collections, statistics as st

def load(p):
    U = collections.defaultdict(list)
    for r in csv.DictReader(open(p)):
        U[int(r['i'])].append((int(r['tick']), float(r['x']), float(r['y']), float(r['vx']), float(r['vy']), float(r['ox']), float(r['oy']),
                               int(r['idle']), r['phase'], r['g']))
    return U

def ang(a, b): return (b - a + 180) % 360 - 180

def run(U, name):
    m = collections.Counter(); T = max(R[-1][0] for R in U.values()); lastorder = 0; firsts = []
    for i, R in U.items():
        g = R[0][9]
        if g in 't': continue
        d = [(0, 0)] + [(R[k][1] - R[k - 1][1], R[k][2] - R[k - 1][2]) for k in range(1, len(R))]
        lm = None; turns = []; rev = 0; bouts = 0; b = False; still = 0; last = 0; pushed = 0; prev = None
        for k in range(1, len(R)):
            s = math.hypot(*d[k])
            pushed += math.hypot(R[k][3] - R[k][5], R[k][4] - R[k][6]) if math.hypot(R[k][5], R[k][6]) < 0.004 else 0
            if s > 0.02:
                if lm and d[k][0] * lm[1] + d[k][1] * lm[2] < 0 and k - lm[0] <= 12: rev += 1
                lm = (k, *d[k]); a = math.degrees(math.atan2(d[k][1], d[k][0]))
                if prev and k - prev[0] <= 2 and abs(ang(prev[1], a)) >= 30: turns.append((k, ang(prev[1], a)))
                prev = (k, a)
            if s > 0.01:
                if not b: bouts += 1; b = True
                still = 0; last = R[k][0]
            else:
                still += 1
                if still >= 6: b = False
            if not R[k][7] and g != 'w': lastorder = max(lastorder, R[k][0])
        zig = sum(1 for (k0, a0), (k1, a1) in zip(turns, turns[1:]) if k1 - k0 <= 3 and a0 * a1 < 0)
        if g != 'w':
            m['zig'] += zig; m['zigU'] += zig >= 2; m['rev'] += rev; m['b3'] += bouts >= 3; m['rest'] = max(m['rest'], last)
            m['push'] = max(m['push'], pushed)
        x0, y0 = R[0][1], R[0][2]
        if g == 'i' and name != 'rally':
            m['far'] = max(m['far'], max(math.hypot(r[1] - x0, r[2] - y0) for r in R))
            m['end'] = max(m['end'], min(math.hypot(R[-1][1] - Q[0][1], R[-1][2] - Q[0][2]) for Q in U.values() if Q[0][9] == 'i'))
        if name in ('cross', 'headon'):
            m['off'] = max(m['off'], max(abs(r[1] - x0) if g == 'b' and name == 'cross' else abs(r[2] - y0) for r in R))
        if g == 'm' and (name.startswith(('melee', 'ring', 'mantis'))):
            hit = [r[0] for r in R if r[8] != 'Ready']
            if hit: m['fire'] += 1; firsts.append(hit[0])
            tail = [r for r in R if r[0] > T - 100]
            m['roam'] += sum(math.hypot(tail[k][1] - tail[k - 1][1], tail[k][2] - tail[k - 1][2]) for k in range(1, len(tail))) > 0.5
    if name == 'rally':
        P = [(R[-1][1], R[-1][2]) for R in U.values() if R[0][9] == 'i']
        mx = st.mean(p[0] for p in P); my = st.mean(p[1] for p in P)
        a = sum((p[0] - mx) ** 2 for p in P); c = sum((p[1] - my) ** 2 for p in P); b2 = sum((p[0] - mx) * (p[1] - my) for p in P)
        h = math.hypot((a - c) / 2, b2); m['asp'] = math.sqrt(((a + c) / 2 + h) / max((a + c) / 2 - h, 1e-9))
    if not name.startswith(('melee', 'ring', 'mantis')): m['after'] = max(0, m['rest'] - lastorder)
    if firsts: m['first'] = st.median(firsts)
    return m

sets = [a.split('=') for a in sys.argv[1:] if '=' in a]
only = [a for a in sys.argv[1:] if '=' not in a]
names = sorted({os.path.basename(p).rsplit('-', 1)[0] for _, d in sets for p in glob.glob(d + '/*-0.csv')})
KEYS = ['zig', 'zigU', 'rev', 'b3', 'rest', 'after', 'push', 'off', 'far', 'end', 'asp', 'fire', 'roam', 'first']
for n in names:
    if only and n not in only[0].split(','): continue
    print('==', n)
    for label, d in sets:
        ps = sorted(glob.glob(f'{d}/{n}-*.csv'))
        if not ps: continue
        ms = [run(load(p), n) for p in ps]
        cells = []
        for k in KEYS:
            if not any(k in m for m in ms): continue
            v = [m[k] for m in ms]; cells.append(f'{k} {st.median(v):.3g}/{max(v):.3g}')
        print(f'  {label:10s} n={len(ps):2d} ' + '  '.join(cells))
