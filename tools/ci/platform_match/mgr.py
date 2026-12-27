"""One loop that keeps workers, supply, buildings and units going."""
from g import *
class M:
    def __init__(s,mkey,wkey,sup,supcost,supsize,suppos,queue,units,wtarget,rally=None,hall='4',wgap=12.5):
        s.mkey=mkey;s.wkey=wkey;s.sup=sup;s.supcost=supcost;s.supsize=supsize;s.suppos=list(suppos)
        s.q=list(queue);s.units=units;s.wt=wtarget;s.w=6;s.lw=-99;s.pend=None;s.supat=[];s.lu=-9;s.li=0;s.lr=0;s.wgap=wgap;s.top=0;s.log=[]
        s.builddur=22
    def recall(s): key('F1'); drag(275,120,472,300); ck('9')
    def order(s,k,x,y): key('F1'); build(k,x,y,'9',s.mkey)
    def idle(s):
        for _ in range(3):
            if not st()['idle']: break
            key('i');key('F1');rc(350,215);W(.05)
        key('F1')
    def step(s,z):
        t=z['t'];m=z['m'];g=z['g']
        res=0
        if s.pend:
            p=s.pend
            if m<p['m0']-p['c']*.6 or t-p['t']>7: s.pend=None
            else: p['m0']=max(p['m0'],m); m-=p['c']; hold_=True      # its price is kept back
        if t-s.li>6:
            s.li=t
            if z['idle']: s.idle(); return
        if t-s.lr>25: s.lr=t; s.recall(); return
        if s.w<s.wt and t-s.lw>=s.wgap-1 and m>=50 and z['s']<z['cap']:
            key('4');key(s.wkey); s.lw=t if s.lw<0 else max(t-2,s.lw+s.wgap); s.w+=1; return
        s.supat=[x for x in s.supat if t-x<s.builddur+4]
        need=not s.pend and z['s']+s.ahead(t)>=z['cap']+s.supsize*len(s.supat)
        if need and s.suppos and z['cap']<200:
            if m>=s.supcost: x,y=s.suppos.pop(0); s.order(s.sup,x,y); s.supat.append(t); s.pend=dict(m0=m,c=s.supcost,t=t); return
            res=s.supcost
        if s.q and t>=s.q[0][0] and not s.pend:
            it=s.q[0]; f=it[1]
            if callable(f): s.q.pop(0); f(s); return
            _,k,x,y,c,gc=it
            if m>=c and g>=gc: s.q.pop(0); s.order(k,x,y); s.pend=dict(m0=m,c=c,t=t); s.log.append((t,k)); return
            res+=c
        if t-s.lu>=s.units['every']:
            s.lu=t
            for grp,k,c,gc,n in s.units['list']:
                if m-res>=c and g>=gc: key(grp)
                for _ in range(n):
                    if m-res>=c and g>=gc and z['s']<z['cap']-.5:
                        key(k,.06,.07); m-=c; g-=gc; z['s']+=1
    def ahead(s,t): return 2 if t<100 else 4 if t<200 else 8 if t<330 else 12
    def run(s,until,halt=5):
        s.top=0
        while True:
            z=st()
            if not z['ok']: W(.1); continue
            if z['t']>=until: return 'time'
            s.top=max(s.top,z['s'])
            if z['s']<s.top-halt: return 'losses'
            s.step(z); W(.08)
