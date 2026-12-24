"""cause.py <csv> <unit> <t0> <t1>: per tick: polar position round the target, velocity split radial/tangential, nearest other unit, mode."""
import csv,sys,math,collections
p,u,t0,t1=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4])
T=collections.defaultdict(dict)
for r in csv.DictReader(open(p)): T[int(r['tick'])][int(r['i'])]=r
tg=max(T[1]);
for t in range(t0,t1+1):
    R=T[t]; a=R[u]; c=R[tg]; cx,cy=float(c['x']),float(c['y']); x,y=float(a['x']),float(a['y'])
    d=math.hypot(x-cx,y-cy); b=math.degrees(math.atan2(y-cy,x-cx))
    vx,vy=float(a['vx']),float(a['vy']); ox,oy=float(a['ox']),float(a['oy'])
    rx,ry=(x-cx)/d,(y-cy)/d
    vr=vx*rx+vy*ry; vt=-vx*ry+vy*rx; orr=ox*rx+oy*ry; ot=-ox*ry+oy*rx
    nb=min(((math.hypot(float(q['x'])-x,float(q['y'])-y)-float(q['r'])-float(a['r']),j,q['mode']) for j,q in R.items() if j not in(u,tg)))
    print(f"{t} d={d:.2f} b={b:7.1f} v r/t={vr:+.3f}/{vt:+.3f} o r/t={orr:+.3f}/{ot:+.3f} {a['mode']:8} {a['anim']:6} pl={a['place']} near={nb[0]:+.2f} #{nb[1]} {nb[2]}")
