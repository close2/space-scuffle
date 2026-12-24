"""kite.py <dir>: scene kite: step-backs (5 shooters x 4 orders a run) that cover less than 0.85 of full speed over the
5 ticks after the first, the worst lag (ticks until a shooter moves back at over half speed), and where idle friends end"""
import csv,glob,sys,math,collections,statistics as st
D=sys.argv[1];V=0.126;M=6;rows=[]
for p in sorted(glob.glob(f"{D}/kite-*.csv")):
    U=collections.defaultdict(dict);G={}
    for r in csv.DictReader(open(p)): U[int(r['i'])][int(r['tick'])]=(float(r['x']),float(r['y']));G[int(r['i'])]=r['g']
    short=0;n=0;lag=0
    for c in range(4):
        t=40+50*c
        for i in G:
            if G[i]!='m': continue
            n+=1; back=U[i][t][0]-U[i][t+M][0]
            short+= back<0.85*V*(M-1)
            lag=max(lag,next((k for k in range(1,M+1) if U[i][t+k-1][0]-U[i][t+k][0]>0.5*V),M+1)-1)
    T=max(U[0]);I=[i for i in G if G[i]=='i']
    disp=[math.hypot(U[i][T][0]-U[i][1][0],U[i][T][1]-U[i][1][1]) for i in I]
    walk=sum(math.hypot(U[i][k][0]-U[i][k-1][0],U[i][k][1]-U[i][k-1][1]) for i in I for k in range(2,T+1))
    rows.append(dict(short=short,of=n,lag=lag,idle_disp50=st.median(disp),idle_dispmax=max(disp),idle_walk_sum=walk))
print("kite      ",' '.join(f"{k}:{st.median(r[k] for r in rows):.3g}/{max(r[k] for r in rows):.3g}" for k in rows[0]),f"short_total:{sum(r['short'] for r in rows)}/{sum(r['of'] for r in rows)}")
