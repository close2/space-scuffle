"""sum.py <dir> [scene...]: the brief's measures, medians over runs, one line a scene.
trem: units that tremble (>=1), T2: twice or more; tn: tremble events; flips: all; f3: units 3+ flips in 15 ticks;
pass: tick the last mover/attacker group unit stops for the first time after its order (last arrival); disp: mean end displacement of idle units;
endmv: units moving in last 100 ticks; last: last moving tick; side: ticks moving >60 deg off the hull on own motion, longest such slide (radii)"""
import csv,sys,glob,os,math,collections,statistics as st,pickle
def dang(a,b): return (b-a+180)%360-180
def load(p):
    c=p+'.pk'
    if os.path.exists(c) and os.path.getmtime(c)>=os.path.getmtime(p): return pickle.load(open(c,'rb'))
    U=collections.defaultdict(list)
    for r in csv.DictReader(open(p)):
        U[int(r['i'])].append((int(r['tick']),float(r['x']),float(r['y']),float(r['deg']),float(r['ox']),float(r['oy']),r['anim'],r['g'],float(r['r'])))
    pickle.dump(dict(U),open(c,'wb')); return U
def run(p):
    U=load(p); o=collections.Counter(); disp=[]; tr=[]
    for i,R in U.items():
        g=R[0][7]
        h=[dang(R[k-1][3],R[k][3]) for k in range(1,len(R))]
        big=[(k,a) for k,a in enumerate(h) if abs(a)>=30]
        t=sum(1 for (k0,a0),(k1,a1) in zip(big,big[1:]) if k1-k0<=3 and a0*a1<0)
        s=lambda k: math.cos(math.radians(R[k][3]))<0
        fl=[k for k in range(1,len(R)) if s(k)!=s(k-1)]
        o['trem']+=t>=1;o['T2']+=t>=2;o['tn']+=t;o['flips']+=len(fl)
        o['f3']+=any(b-a<=15 for a,b in zip(fl,fl[2:]))
        d=[math.hypot(R[k][1]-R[k-1][1],R[k][2]-R[k-1][2]) for k in range(1,len(R))]
        mv=[R[k+1][0] for k,x in enumerate(d) if x>0.01]
        if mv: o['last']=max(o['last'],mv[-1])
        o['endmv']+=any(x>0.01 for x in d[-100:])
        e=math.hypot(R[-1][1]-R[0][1],R[-1][2]-R[0][2])
        if g=='i': disp.append(e)
        if g in 'mabx':
            own=[R[k][0] for k in range(len(R)) if math.hypot(R[k][4],R[k][5])>0.03]
            if own: tr.append(own[-1])
        w=[(k,math.degrees(math.atan2(R[k][5],R[k][4]))) for k in range(len(R)) if math.hypot(R[k][4],R[k][5])>0.01]
        o['jit']+=sum(1 for (k0,a0),(k1,a1) in zip(w,w[1:]) if k1-k0<=3 and abs(dang(a0,a1))>=45)
        ww=[(w[q][0],dang(w[q-1][1],w[q][1])) for q in range(1,len(w)) if w[q][0]-w[q-1][0]<=3]; ww=[x for x in ww if abs(x[1])>=30]
        o['pt']+=sum(1 for (k0,a0),(k1,a1) in zip(ww,ww[1:]) if k1-k0<=3 and a0*a1<0)
        acc=0
        for k in range(1,len(R)):
            v=math.hypot(R[k][4],R[k][5])
            if v>0.004 and abs(dang(R[k][3],math.degrees(math.atan2(R[k][5],R[k][4]))))>60:
                acc+=v; o['side']+=1; o['slide']=max(o['slide'],acc/R[k][8])
            else: acc=0
    o['pass']=st.median(tr) if tr else 0; o['disp']=st.mean(disp) if disp else 0
    o['passmax']=max(tr) if tr else 0
    return o
if __name__=='__main__':
    D=sys.argv[1]; ks='trem T2 tn flips f3 pass passmax disp endmv last side slide jit pt'.split()
    names=sys.argv[2:] or sorted({os.path.basename(p).rsplit('-',1)[0] for p in glob.glob(D+'/*.csv')})
    print(f"{'scene':15}"+''.join(f'{k:>9}' for k in ks))
    for n in names:
        R=[run(p) for p in sorted(glob.glob(f'{D}/{n}-*.csv'))]
        if R: print(f'{n:15}'+''.join(f'{st.mean(r[k] for r in R):9.2f}' for k in ks))
