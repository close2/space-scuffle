"""lay.py <run.csv> <tick>: every unit of one tick by distance from the target (the last unit), with bearing, speed and state."""
import csv,sys,math,collections
p,t=sys.argv[1],int(sys.argv[2])
R={int(r['i']):r for r in csv.DictReader(open(p)) if int(r['tick'])==t}
tg=max(R);cx,cy=float(R[tg]['x']),float(R[tg]['y'])
for i,a in sorted(R.items(),key=lambda q:math.hypot(float(q[1]['x'])-cx,float(q[1]['y'])-cy)):
    x,y=float(a['x']),float(a['y']);print(i,f"d={math.hypot(x-cx,y-cy):.2f} b={math.degrees(math.atan2(y-cy,x-cx)):7.1f} sp={math.hypot(float(a['vx']),float(a['vy'])):.3f} {a['mode']} {a['anim']} {a['phase']} r={a['r']}")
