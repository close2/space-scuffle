"""mv.py <dir> <scene> <px> <py> [order tick]: movers ('m'): lag to full speed, farthest from the point at the end,
tick of last motion after the order, idle friends' end displacement; median/worst over runs"""
import csv,glob,sys,math,collections,statistics as st
D,N,PX,PY=sys.argv[1],sys.argv[2],float(sys.argv[3]),float(sys.argv[4]);T0=int(sys.argv[5]) if len(sys.argv)>5 else 10
rows=[]
for p in sorted(glob.glob(f"{D}/{N}-*.csv")):
    U=collections.defaultdict(list)
    for r in csv.DictReader(open(p)): U[int(r['i'])].append((int(r['tick']),float(r['x']),float(r['y']),r['g']))
    sp=lambda R,k: math.hypot(R[k][1]-R[k-1][1],R[k][2]-R[k-1][2])
    M=[i for i in U if U[i][0][3]=='m'];I=[i for i in U if U[i][0][3]=='i']
    vmax=max(sp(U[i],k) for i in M for k in range(1,len(U[i])))
    lag=[next((k-T0 for k in range(T0,len(U[i])) if sp(U[i],k)>0.8*vmax),999) for i in M]
    cx=sum(U[i][0][1] for i in M)/len(M);cy=sum(U[i][0][2] for i in M)/len(M)
    far=[math.hypot(U[i][-1][1]-PX-(U[i][0][1]-cx if N!='stop' else 0),U[i][-1][2]-PY-(U[i][0][2]-cy if N!='stop' else 0)) for i in M]
    last=max([k for i in U for k in range(1,len(U[i])) if sp(U[i],k)>0.01]+[T0])-T0
    disp=[math.hypot(U[i][-1][1]-U[i][0][1],U[i][-1][2]-U[i][0][2]) for i in I]
    path=[sum(sp(U[i],k) for k in range(1,len(U[i]))) for i in I]
    rows.append(dict(lag=max(lag),far=max(far),still_at=last,idle_disp=max(disp),idle_walk_sum=sum(path),idle_moved=sum(d>0.05 for d in disp)))
print(f"{N:9}",' '.join(f"{k}:{st.median(r[k] for r in rows):.3g}/{max(r[k] for r in rows):.3g}" for k in rows[0]))
