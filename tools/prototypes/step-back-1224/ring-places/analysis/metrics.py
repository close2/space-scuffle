"""metrics.py <dir> [<dir>...]: one set of measures for every variant; per scene, median [worst] of 20 runs.
wig    = side wiggles a player can see: sideways offset from the 7-tick mean of over 2 px to both sides within 6 ticks (motion-look-2 wig.py)
fire   = units in mode Attack at the end; full = first tick at which as many attack as at the end
going  = units that still walk in the last 100 ticks (over 0.3 cells); walk = cells walked per unit
ring_deaths: refill = ticks after the last death (t560) until 16 attack again; lost = attacker-ticks missing after t400
stop/cross/small25: rest = last tick anybody moves; zig = path zigzags (me.py); slide = longest slide without walking"""
import csv,sys,glob,math,collections,re,statistics as st
SC='/home/spacescuffle/scratch/motion-look-2/scenes/'
def px_of(n):
    n={'ring_move':'ring_short','ring_deaths':'ring_short'}.get(n,n)
    try: return 756/float(re.search(r'distance: ([\d.]+)',open(SC+n+'.board.ron').read()).group(1))
    except Exception: return 756/40
def load(p):
    U=collections.defaultdict(dict)
    for r in csv.DictReader(open(p)): U[int(r['i'])][int(r['tick'])]=(float(r['x']),float(r['y']),r['mode'],r['g'],float(r['ox']),float(r['oy']),r['anim'])
    return U
def wig(R,px):
    dev=[];n=0;mx=0
    for k in range(3,len(R)-3):
        ax=sum(q[0] for q in R[k-3:k+4])/7;ay=sum(q[1] for q in R[k-3:k+4])/7
        vx=R[k+3][0]-R[k-3][0];vy=R[k+3][1]-R[k-3][1];l=math.hypot(vx,vy)
        s=((R[k][0]-ax)*vy-(R[k][1]-ay)*vx)/l*px if l>0.1 else 0
        dev.append(s);mx=max(mx,abs(s))
    last=-9
    for k in range(len(dev)):
        if abs(dev[k])>2 and any(dev[j]*dev[k]<0 and abs(dev[j])>2 for j in range(max(0,k-6),k)) and k-last>6: n+=1;last=k
    return n,mx
def dang(a,b): return (b-a+180)%360-180
def zig(R):
    w=[(k,math.degrees(math.atan2(R[k][5],R[k][4]))) for k in range(len(R)) if math.hypot(R[k][4],R[k][5])>0.01]
    ww=[(w[q][0],dang(w[q-1][1],w[q][1])) for q in range(1,len(w)) if w[q][0]-w[q-1][0]<=3]
    ww=[x for x in ww if abs(x[1])>=30]
    return sum(1 for (k0,a0),(k1,a1) in zip(ww,ww[1:]) if k1-k0<=3 and a0*a1<0)
def slide(R):
    acc=best=0
    for k in range(1,len(R)):
        d=math.hypot(R[k][0]-R[k-1][0],R[k][1]-R[k-1][1])
        if d>0.03 and R[k][6]!='Walk': acc+=d;best=max(best,acc)
        elif d>0.01: acc=0
    return best
def f(v): return f'{st.median(v):.3g} [{max(v):.3g}]'
SCENES=('ring_short','ring_long','ring_deaths','ring_move','melee_open','melee_corridor','stop','cross','small25')
for D in sys.argv[1:]:
    print('==',D)
    for n in SCENES:
        ps=sorted(glob.glob(f'{D}/{n}-*.csv'))
        if not ps: continue
        px=px_of(n);rows=collections.defaultdict(list)
        for p in ps:
            U=load(p);T=max(max(v) for v in U.values());m=[i for i in U if U[i][1][3] not in 't#']
            w=0;mxo=0;walk=[];going=0;z=0;sl=0;lastmove=0
            for i in m:
                ts=sorted(U[i]);R=[U[i][t] for t in ts]
                a,b=wig(R,px);w+=a;mxo=max(mxo,b);z+=zig(R);sl=max(sl,slide(R))
                st_=[math.hypot(R[k][0]-R[k-1][0],R[k][1]-R[k-1][1]) for k in range(1,len(R))]
                walk.append(sum(st_));going+=sum(st_[-100:])>0.3 and ts[-1]==T
                lastmove=max([lastmove]+[ts[k+1] for k,d in enumerate(st_) if d>0.01])
            rows['wig'].append(w);rows['off_px'].append(mxo);rows['zig'].append(z)
            if n.startswith('ring') or n.startswith('melee'):
                c=collections.Counter()
                for i in m:
                    for t,q in U[i].items(): c[t]+=q[2]=='Attack'
                rows['fire'].append(c[T]);rows['going'].append(going);rows['walk'].append(st.mean(walk))
                if n in('ring_short','ring_long','melee_open','melee_corridor'): rows['full'].append(min(t for t in c if all(c[u]>=c[T] for u in range(t,T+1))))
                if n=='ring_deaths':
                    full=c[399];k=[t for t in sorted(c) if t>560 and c[t]>=full]
                    rows['refill'].append(k[0]-560 if k else 140);rows['lost'].append(sum(max(0,full-c[t]) for t in c if t>400))
                    rows['fire14'].append(sum(1 for t in range(401,T+1) if c[t]<full))
            else:
                rows['rest'].append(lastmove);rows['slide'].append(sl)
        print(f' {n:15}'+' | '.join(f'{k} {f(v)}' for k,v in rows.items()))
