"""fight.py <dir> <scene>: the second question. Per 50 ticks from the attackers' order (tick 800): small units alive,
those of them that fight (an order or a weapon not at rest), attackers alive; median over the runs. Then per run the
ticks at which half and 90 % of the living small units fight, and how many never fought."""
import csv, sys, glob, collections, statistics as st
D, N = sys.argv[1], sys.argv[2]; rows = collections.defaultdict(list); summ = []
for p in sorted(glob.glob(f'{D}/{N}-*.csv')):
    A = collections.Counter(); F = collections.Counter(); E = collections.Counter(); ever = set(); allu = set()
    for r in csv.DictReader(open(p)):
        t = int(r['tick'])
        if r['g'] == 't': E[t] += 1
        elif r['g'] == 's':
            allu.add(r['i'])
            if t < 800: continue
            A[t] += 1
            if r['idle'] == '0' or r['phase'] != 'Ready': F[t] += 1; ever.add(r['i'])
    for t in range(800, max(A) + 1, 50): rows[t].append((A[t], F[t], E[t]))
    first = min((t for t in F if F[t] > 0), default=None)
    half = next((t for t in sorted(A) if F[t] * 2 >= A[t] and F[t] > 0), None); most = next((t for t in sorted(A) if F[t] * 10 >= A[t] * 9 and F[t] > 0), None)
    summ.append((first, half, most, len(allu) - len(ever), A[max(A)], E[max(A)]))
print(N, D); print(' tick alive fight enemy')
for t in sorted(rows): print(f' {t:4d}', *(f'{st.median(c[k] for c in rows[t]):5.1f}' for k in range(3)))
f = lambda k: [s[k] for s in summ if s[k] is not None]
print(' first fighter at', st.median(f(0)), ' half fight at', st.median(f(1)) if f(1) else None, f'({len(f(1))} runs)', ' 90 % at', st.median(f(2)) if f(2) else None, f'({len(f(2))} runs)',
      ' never fought', st.median(f(3)), '/', max(f(3)), ' left', st.median(f(4)), ' enemies left', st.median(f(5)))
