"""duty.py <scene>: what changes about a walker's duty, and what is true at each visible wiggle (wig.py definition)."""
import csv,sys,glob,math,collections,re,statistics as st
n=sys.argv[1];DIR=sys.argv[2]
d=float(re.search(r'distance: ([\d.]+)',open(f'/home/spacescuffle/scratch/motion-look-2/scenes/{n}.board.ron').read()).group(1));px=756/d
idmap={e:e-15 for e in range(15,80)};duty=[];prev=0
for l in open(f'{DIR}/{n}.err'):
    f=l.strip().replace('[','').replace(']','').split(',')
    if f[0]=='ID': idmap[int(f[2])]=int(f[1])
    elif f[0]=='DUTY':
        t=int(f[1])
        if t<prev or not duty: duty.append(collections.defaultdict(dict))
        prev=t
        duty[-1][int(f[2])][t]=(f[3],)+tuple(float(x) for x in f[4:])
tot=collections.Counter();W=collections.Counter();NW=0;rows=[]
for run,Dd in enumerate(duty):
    U=collections.defaultdict(dict)
    for r in csv.DictReader(open(f'{DIR}/{n}-{run}.csv')): U[int(r['i'])][int(r['tick'])]=(float(r['x']),float(r['y']),r['mode'],float(r['r']),math.hypot(float(r['vx']),float(r['vy'])),r['g'])
    tg=[i for i in U if U[i][1][5]=='t'][0]
    Du={idmap[e]:v for e,v in Dd.items() if e in idmap}
    def brg(t,x,y): return math.atan2(y-U[tg][t][1],x-U[tg][t][0])
    chg=collections.defaultdict(list)   # unit -> ticks at which its duty changed, with kind
    for i,v in Du.items():
        ts=sorted(v)
        for a,b in zip(ts,ts[1:]):
            if b-a>1: continue
            A,B=v[a],v[b]
            if A[0]!=B[0]: chg[i].append((b,'kind '+A[0]+'>'+B[0]));tot['kind '+A[0]+'>'+B[0]]+=1
            elif A[0]=='G':
                da=(brg(b,B[1],B[2])-brg(a,A[1],A[2])+math.pi)%(2*math.pi)-math.pi
                if abs(da)*3.4>0.3:
                    # side: which way round from the unit
                    ub=brg(b,*U[i][b][:2]); sa=(brg(a,A[1],A[2])-ub+math.pi)%(2*math.pi)-math.pi; sb=(brg(b,B[1],B[2])-ub+math.pi)%(2*math.pi)-math.pi
                    k='side' if sa*sb<0 and min(abs(sa),abs(sb))>0.2 else 'place'
                    chg[i].append((b,k));tot[k]+=1
    for i,Rd in U.items():
        if i==tg: continue
        ts=sorted(Rd);R=[Rd[t] for t in ts];dev=[]
        for k in range(3,len(R)-3):
            ax=sum(q[0] for q in R[k-3:k+4])/7;ay=sum(q[1] for q in R[k-3:k+4])/7
            vx=R[k+3][0]-R[k-3][0];vy=R[k+3][1]-R[k-3][1];l=math.hypot(vx,vy)
            dev.append(((R[k][0]-ax)*vy-(R[k][1]-ay)*vx)/l*px if l>0.1 else 0)
        last=-9
        for k in range(len(dev)):
            if abs(dev[k])>2 and any(dev[j]*dev[k]<0 and abs(dev[j])>2 for j in range(max(0,k-6),k)) and k-last>6:
                last=k;t=ts[k+3];x,y,m,r,sp,g=Rd[t];NW+=1
                near=[c for c in chg[i] if -10<=c[0]-t<=3]
                kind=Du.get(i,{}).get(t,('none',))[0]
                touch=[(j,q[t]) for j,q in U.items() if j!=i and t in q and math.hypot(q[t][0]-x,q[t][1]-y)-q[t][3]-r<0.05]
                tw=[(j,q) for j,q in touch if q[2]=='Move' and q[4]>0.03]
                slow=any(q[4]<0.85*max(sp,0.1) for j,q in tw)
                lastleg=any(Du.get(j,{}).get(t,('x',0,0,0,0,9,9))[0]=='G' and Du[j][t][5]>Du[j][t][6]+1e-6 or (Du.get(j,{}).get(t,('x',))[0]=='G' and Du[j][t][5]<2.0) for j,q in tw)
                key=('duty changed: '+'/'.join(sorted({c[1].split()[0] for c in near}))) if near else ('touches walker'+(' that is slower' if slow else '')) if tw else ('touches standing' if touch else 'touches nothing')
                W[(kind,key)]+=1
print(n,'runs',len(duty),'| duty changes a run:',{k:round(v/len(duty),1) for k,v in tot.most_common()})
print(' wiggles',NW,'=',round(NW/len(duty),1),'a run')
for k,v in W.most_common(14): print(f'  {v:5} {100*v/NW:5.1f}%  duty {k[0]:5} {k[1]}')
