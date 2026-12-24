"""ramp.py <dir>: ramp scenes: movers that end on the ramp (36 <= x < 40) or below it, idle friends moved; median/worst of the runs"""
import csv,glob,sys,math,collections,statistics as st
for sc in ('ramp_top','ramp_mouth'):
    rows=[]
    for p in sorted(glob.glob(f'{sys.argv[1]}/{sc}-*.csv')):
        F={};L={}
        for r in csv.DictReader(open(p)):
            i=int(r['i']); F.setdefault(i,r); L[i]=r
        M=[i for i in F if F[i]['g']=='m']; I=[i for i in F if F[i]['g']=='i']
        d=lambda i: math.hypot(float(L[i]['x'])-float(F[i]['x']),float(L[i]['y'])-float(F[i]['y']))
        rows.append(dict(on_ramp=sum(36<=float(L[i]['x'])<40 for i in M),below=sum(float(L[i]['x'])<36 for i in M),idle_moved=sum(d(i)>0.05 for i in I),idle_far=max([d(i) for i in I]+[0]),unfinished=sum(L[i]['idle']=='0' for i in M)))
    if rows: print(f'{sc:10}',' '.join(f'{k}:{st.median(r[k] for r in rows):.3g}/{max(r[k] for r in rows):.3g}' for k in rows[0]))
