"""wigcls.py <dir> <scene>: classify each visible wiggle (wig.py definition) by what the unit touches at that tick."""
import csv,sys,glob,math,collections,re
D,n=sys.argv[1:3]
d=float(re.search(r'distance: ([\d.]+)',open(f'/home/spacescuffle/scratch/motion-look-2/scenes/{n if n!="ring_move" else "ring_short"}.board.ron').read()).group(1));px=756/d
C=collections.Counter();tot=0;rad=[];per=[]
for p in sorted(glob.glob(f'{D}/{n}-*.csv')):
    U=collections.defaultdict(dict)
    for r in csv.DictReader(open(p)): U[int(r['i'])][int(r['tick'])]=(float(r['x']),float(r['y']),r['mode'],float(r['r']),math.hypot(float(r['vx']),float(r['vy'])),r['g'])
    tg=[i for i in U if U[i][1][5]=='t']; tg=tg[0] if tg else None
    k0=0
    for i,Rd in U.items():
        ts=sorted(Rd);R=[Rd[t] for t in ts];dev=[]
        for k in range(3,len(R)-3):
            ax=sum(q[0] for q in R[k-3:k+4])/7;ay=sum(q[1] for q in R[k-3:k+4])/7
            vx=R[k+3][0]-R[k-3][0];vy=R[k+3][1]-R[k-3][1];l=math.hypot(vx,vy)
            dev.append(((R[k][0]-ax)*vy-(R[k][1]-ay)*vx)/l*px if l>0.1 else 0)
        last=-9
        for k in range(len(dev)):
            if abs(dev[k])>2 and any(dev[j]*dev[k]<0 and abs(dev[j])>2 for j in range(max(0,k-6),k)) and k-last>6:
                last=k;t=ts[k+3];x,y,m,r,sp,g=Rd[t];tot+=1;k0+=1
                nb=sorted((math.hypot(q[t][0]-x,q[t][1]-y)-q[t][3]-r,q[t][2],q[t][4],j) for j,q in U.items() if j!=i and t in q)
                touching=[b for b in nb if b[0]<0.05]
                kinds=set()
                for b in touching: kinds.add(('target' if b[3]==tg else b[1]+('-moving' if b[2]>0.03 else '-still')))
                C[m+' touches '+('+'.join(sorted(kinds)) or 'nothing')]+=1
                if tg is not None: rad.append(round(math.hypot(x-U[tg][t][0],y-U[tg][t][1])*2)/2)
    per.append(k0)
print(n,'wiggles',tot,'per run',sorted(per)[len(per)//2])
for k,v in C.most_common(12): print(f'  {v:5} {100*v/tot:5.1f}%  {k}')
print('  distance from target:',sorted(collections.Counter(rad).items()))
