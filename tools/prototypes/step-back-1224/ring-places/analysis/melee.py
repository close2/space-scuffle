"""melee2.py <scene>: melee wiggles against real moves of the unit's place (SEEK log)."""
import csv,sys,math,collections,re
n=sys.argv[1]
d=float(re.search(r'distance: ([\d.]+)',open(f'/home/spacescuffle/scratch/motion-look-2/scenes/{n}.board.ron').read()).group(1));px=756/d
idmap={};S=[];prev=0
for l in open(f'diag/{n}.err'):
    f=l.strip().replace('[','').replace(']','').split(',')
    if f[0]=='ID': idmap[int(f[2])]=int(f[1])
    elif f[0]=='SEEK':
        t=int(f[1])
        if t<prev or not S: S.append(collections.defaultdict(dict))
        prev=t;S[-1][int(f[2])][t]=(float(f[3]),float(f[4]),int(f[5]))
W=collections.Counter();NW=0;ch=collections.Counter();base=[0,0];jump=[]
for run,Sd in enumerate(S):
    U=collections.defaultdict(dict)
    for r in csv.DictReader(open(f'diag/{n}-{run}.csv')): U[int(r['i'])][int(r['tick'])]=(float(r['x']),float(r['y']),r['mode'],float(r['r']),math.hypot(float(r['vx']),float(r['vy'])),r['g'])
    Su={idmap[e]:v for e,v in Sd.items() if e in idmap}
    for i,Rd in U.items():
        if Rd[1][5]!='m': continue
        v=Su.get(i,{});tsv=sorted(v);pc=[]
        for a,b in zip(tsv,tsv[1:]):
            if b-a==1:
                dd=math.hypot(v[a][0]-v[b][0],v[a][1]-v[b][1])
                if dd>0.3: pc.append(b);jump.append(dd);ch['place moved (row %d>%d)'%(v[a][2],v[b][2]) if v[a][2]!=v[b][2] else 'place moved, same row']+=1
        ts=sorted(Rd);R=[Rd[t] for t in ts];dev=[]
        for k in range(len(R)):
            if R[k][2]=='Move' and R[k][4]>0.03: base[1]+=1;base[0]+=any(-10<=c-ts[k]<=3 for c in pc)
        for k in range(3,len(R)-3):
            ax=sum(q[0] for q in R[k-3:k+4])/7;ay=sum(q[1] for q in R[k-3:k+4])/7
            vx=R[k+3][0]-R[k-3][0];vy=R[k+3][1]-R[k-3][1];l=math.hypot(vx,vy)
            dev.append(((R[k][0]-ax)*vy-(R[k][1]-ay)*vx)/l*px if l>0.1 else 0)
        last=-9
        for k in range(len(dev)):
            if abs(dev[k])>2 and any(dev[j]*dev[k]<0 and abs(dev[j])>2 for j in range(max(0,k-6),k)) and k-last>6:
                last=k;t=ts[k+3];x,y,m,r,sp=Rd[t][:5];NW+=1
                a=any(-10<=c-t<=3 for c in pc)
                touch=[q[t] for j,q in U.items() if j!=i and t in q and math.hypot(q[t][0]-x,q[t][1]-y)-q[t][3]-r<0.05]
                tk='walker' if any(q[2]=='Move' and q[4]>0.03 for q in touch) else 'standing' if touch else 'nothing'
                W[('place moved' if a else 'place kept')+', touches '+tk]+=1
R=len(S);print(n,'wiggles a run',NW/R,'| a run:',{k:round(c/R,1) for k,c in ch.most_common(6)},'| median jump',sorted(jump)[len(jump)//2] if jump else 0,'| base rate',round(base[0]/max(1,base[1]),3))
for k,c in W.most_common(8): print(f'  {c:5} {100*c/NW:5.1f}%  {k}')
