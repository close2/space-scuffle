"""rest.py <dir> [-v]: per scene medians/max over runs: arrival of the last mover, waves after, ticks to rest, displacement, shape, late movers"""
import csv,glob,os,sys,math,collections,statistics as st
D=sys.argv[1];V='-v' in sys.argv
def load(p):
    U=collections.defaultdict(list)
    for r in csv.DictReader(open(p)): U[int(r['i'])].append((int(r['tick']),float(r['x']),float(r['y']),int(r['idle']),r['g']))
    return U
def shape(P):
    n=len(P);mx=sum(p[0] for p in P)/n;my=sum(p[1] for p in P)/n
    a=sum((p[0]-mx)**2 for p in P);b=sum((p[1]-my)**2 for p in P);c=sum((p[0]-mx)*(p[1]-my) for p in P)
    t=0.5*math.atan2(2*c,a-b)
    e=lambda t:(lambda q:max(q)-min(q)+0.75)([p[0]*math.cos(t)+p[1]*math.sin(t) for p in P])
    l,w=e(t),e(t+math.pi/2);return max(l,w)/min(l,w)
def run(n,p,long=False):
    U=load(p);T=len(U[0]);mv=[set() for _ in range(T)]
    for i,R in U.items():
        for k in range(1,T):
            if math.hypot(R[k][1]-R[k-1][1],R[k][2]-R[k-1][2])>0.01: mv[k].add(i)
    movers=[i for i,R in U.items() if R[0][4] in 'mnab'] or [i for i,R in U.items() if R[0][4]=='i']
    # last arrival: last busy->idle change of a commanded unit; k is the row
    arr=0
    for i in movers:
        R=U[i]; arr=max([arr]+[k for k in range(1,T) if R[k][3] and not R[k-1][3]])
    if any(not U[i][-1][3] for i in movers): arr=T-1
    crowd={i for i in U if U[i][0][4]!='w'}
    waves=0;still=99;rest=arr;pk=0
    for k in range(arr+1,T):
        m=mv[k]&crowd
        if m:
            if still>=6: waves+=1
            still=0;rest=k;pk=max(pk,len(m))
        else: still+=1
    r=dict(arrive=arr,waves=waves,rest=rest-arr,peak=pk,end25=len(set().union(*mv[-25:])&crowd))
    s=[i for i in U if U[i][0][4]=='i']
    if n!='rally' and s:
        d=sorted(math.hypot(U[i][-1][1]-U[i][0][1],U[i][-1][2]-U[i][0][2]) for i in s);r['disp50']=d[len(d)//2];r['dispmax']=d[-1]
    if n=='rally': r['shape']=shape([U[i][-1][1:3] for i in s])
    if n in('rally','stop'):
        b=[]
        for i in s:
            c=0;q=99
            for k in range(1,T):
                if i in mv[k]: c+=q>=6;q=0
                else: q+=1
            b.append(c)
        r['bouts50']=st.median(b);r['boutsmax']=max(b)
    if long:
        w=[i for i in U if U[i][0][4]=='w'];back=[]
        for i in w:
            R=U[i];g=sum(math.hypot(R[k][1]-R[k-1][1],R[k][2]-R[k-1][2]) for k in range(1,T) if R[k][3] and R[k-1][3] and R[k][0]>700)
            if g>3: back.append((i,round(g,1)))
        r['walkback']=len(back);r['endw']=len(set().union(*mv[-25:])&set(w));r['idlew']=sum(U[i][-1][3] for i in w)
    return r
for d,l in((D,False),(D+'/long',True)):
    F=collections.defaultdict(list)
    for p in glob.glob(d+'/*.csv'): F[os.path.basename(p).rsplit('-',1)[0]].append(p)
    for n in sorted(F):
        Rr=[run(n,p,l) for p in sorted(F[n],key=lambda p:int(p[:-4].rsplit('-',1)[1]))]
        if V: [print(' ',k,{a:round(b,2) for a,b in x.items()}) for k,x in enumerate(Rr)]
        print(f"{n+('-long' if l else ''):11}",' '.join(f"{k}:{st.median(x[k] for x in Rr):.4g}/{max(x[k] for x in Rr):.4g}" for k in Rr[0]),*( [f"runs-walkback:{sum(x['walkback']>0 for x in Rr)}"] if l else []))
