"""rest.py <dir> [scene,...]: how the ordered group rests, at the last tick of each run; median/worst over the runs.
  nn     small units ('s'): distance from each to its nearest small neighbour, median unit / worst unit, world units
  gap    least room between two bodies of the scene (negative: they overlap)
  room   least room round a big body ('b', 'c')
  ext    farthest ordered unit from the group's middle
  far    farthest ordered unit from the commanded point
  rest   last tick on which an ordered unit moves more than 0.01
"""
import csv, sys, glob, os, math, collections, statistics as st
def load(p):
    U = collections.defaultdict(list)
    for r in csv.DictReader(open(p)):
        U[int(r['i'])].append((int(r['tick']), float(r['x']), float(r['y']), float(r['r']), r['g']))
    return U
T = {'gp_wall': (46, 23.3), 'gp_wall_plain': (46, 23.3), 'gp_hall': (52, 32.5)}
def run(U, name):
    E = [(R[-1][1], R[-1][2], R[-1][3], R[-1][4]) for R in U.values() if R[-1][4] != 't']
    S = [e for e in E if e[3] == 's']; B = [e for e in E if e[3] in 'bc']; G = S + B
    d = lambda a, b: math.hypot(a[0] - b[0], a[1] - b[1])
    nn = [min(d(a, b) for b in S if b is not a) for a in S]
    gap = min(d(a, b) - a[2] - b[2] for k, a in enumerate(E) for b in E[k + 1:])
    m = dict(nn=st.median(nn), nnmax=max(nn), gap=gap)
    if B: m['room'] = min(d(a, b) - a[2] - b[2] for a in B for b in E if b is not a)
    cx = st.mean(e[0] for e in G); cy = st.mean(e[1] for e in G); t = T.get(name, (46, 32))
    m['ext'] = max(d(e, (cx, cy)) for e in G); m['far'] = max(d(e, t) for e in G)
    m['rest'] = max([R[k][0] for R in U.values() if R[0][4] in 'sbc' for k in range(1, len(R)) if math.hypot(R[k][1] - R[k-1][1], R[k][2] - R[k-1][2]) > 0.01] + [0])
    return m
D = sys.argv[1]; only = sys.argv[2].split(',') if len(sys.argv) > 2 else None
for n in sorted({os.path.basename(p).rsplit('-', 1)[0] for p in glob.glob(D + '/gp_*-0.csv')}):
    if (only and n not in only) or 'fight' in n: continue
    ms = [run(load(p), n) for p in sorted(glob.glob(f'{D}/{n}-*.csv'))]
    print(f'{n:14s}', '  '.join(f'{k} {st.median(m[k] for m in ms):.3g}/{(min if k in ("gap","room") else max)(m[k] for m in ms):.3g}' for k in ms[0]))
