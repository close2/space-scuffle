"""stir.py <dir> [scene,...]: what the late big bodies do to the small ones that already rest; median/worst over runs.
  t1     tick at which every small unit ('s', 'i') has been still for 10 ticks for the first time
  big    last tick on which a big body ('b', 'c') moves more than 0.01
  moved  small units that are afterwards more than 0.05 from where they stood at t1, at any time / at the end
  most   the farthest of them at any time, world units;  walk: summed path of the small units after t1
"""
import csv, sys, glob, os, math, collections, statistics as st
def run(p):
    U = collections.defaultdict(list)
    for r in csv.DictReader(open(p)): U[int(r['i'])].append((float(r['x']), float(r['y']), r['g']))
    S = [R for R in U.values() if R[0][2] in 'si']; B = [R for R in U.values() if R[0][2] in 'bc']
    n = min(len(R) for R in U.values()); sp = lambda R, k: math.hypot(R[k][0] - R[k-1][0], R[k][1] - R[k-1][1])
    still = 0; t1 = n - 1
    for k in range(11, n):
        still = still + 1 if all(sp(R, k) <= 0.01 for R in S) else 0
        if still >= 10: t1 = k; break
    d = lambda R, k: math.hypot(R[k][0] - R[t1][0], R[k][1] - R[t1][1])
    far = [max(d(R, k) for k in range(t1, n)) for R in S]
    return dict(t1=t1, big=max([k for R in B for k in range(1, n) if sp(R, k) > 0.01] + [0]), moved=sum(f > 0.05 for f in far),
                end=sum(d(R, n - 1) > 0.05 for R in S), most=max(far), walk=sum(sp(R, k) for R in S for k in range(t1 + 1, n)))
D = sys.argv[1]; only = sys.argv[2].split(',') if len(sys.argv) > 2 else None
for n in sorted({os.path.basename(p).rsplit('-', 1)[0] for p in glob.glob(D + '/gp_*-0.csv')}):
    if (only and n not in only) or 'fight' in n or 'plain' in n: continue
    ms = [run(p) for p in sorted(glob.glob(f'{D}/{n}-*.csv'))]
    print(f'{n:13s}', '  '.join(f'{k} {st.median(m[k] for m in ms):.3g}/{max(m[k] for m in ms):.3g}' for k in ms[0]))
