"""World-coordinate layer on mgr.M for Sunken Quarry, player at (14.5,13.5)."""
from mgr import *; import mgr
from w import Cam
MAP='quarry'   # quarry | arena | canyon
SZ={'quarry':96,'arena':64,'canyon':64}[MAP]
if MAP=='quarry': F1=Cam(16.5,15.5); HALL=(14.5,13.5); MIN=(8,13.5); GT=(15.5,6.5); GB=(16.5,20.5); EN=(81,82)
if MAP=='arena': F1=Cam(16.5,9.,23.5); HALL=(11.5,5.5); MIN=(5,5.5); GT=(4.5,11.5); GB=(13.5,12.5); EN=(43.5,54.5)
if MAP=='canyon': F1=Cam(12,11.5,23.); HALL=(8.5,8.5); MIN=(10,14.5); GT=(1.5,1.5); GB=(10.5,1.5); EN=(55.5,55.5)
J=os.environ.get('SIDE')=='j'
if J: F1=Cam(79.5,83.5); mir=lambda x,z:(96-x,96-z)
HI=False
if HI:
    _o=F1; F1=Cam(*F1.t,F1.d,1920,28,900); _C=Cam
    def Cam(x,z,d=22.): return _C(x,z,d,1920,28,900)
    _cl=cl
    def cl(x,y): _cl(x+640,y) if y<20 and x>1000 else _cl(x,y)
    mgr.cl=cl; import g; g.cl=cl
    def paused():
        a=np.asarray(grab().crop((905,202,1015,240))).astype(int); return ((a.min(2)>235).sum()>150)
    g.paused=paused
def S(x,z,c=None): return (c or F1).s(*(mir(x,z) if J else (x,z)))
def mm(x,z):
    if J: x,z=mir(x,z)
    return round(4+x*173/SZ), round((904 if HI else 544)+z*173/SZ)
def look(x,z): cl(*mm(x,z)); W(.15); return Cam(x,z)
def wcl(x,z,c=F1): cl(*S(x,z,c))
def wrc(x,z,c=F1): rc(*S(x,z,c))
def mrc(x,z): rc(*mm(x,z))
def amove(x,z,sel='F5'): key(sel); key('q'); cl(*mm(x,z))
def begin():
    import g
    grab().save(f'{g.OUT}/begin-{g.SIDE}-0.png'); look(16.5,12.5 if J else 15.5); W(1.2); grab().save(f'{g.OUT}/begin-{g.SIDE}-1.png'); W(.3); ck('F1'); W(.3); ck('F1'); key('F1'); W(.3); grab().save(f'{g.OUT}/begin-{g.SIDE}-2.png')
WB={'quarry':(372,140,522,400),'arena':(290,130,458,330),'canyon':(400,318,720,400)}[MAP]
GF={'quarry':(470,212,514,300),'arena':(395,185,440,235),'canyon':(470,212,514,300)}[MAP]
if HI: WB,GF=[(*F1.s(*_o.w(*b[:2])),*F1.s(*_o.w(*b[2:]))) for b in (WB,GF)]
if J: WB=(800,140,960,440)
def wbox(): drag(*WB)
class PM(M):
    def recall(s): key('F1'); wbox(); ck('9')
    def order(s,k,x,z):
        key('F1'); key('9'); key(s.mkey); key(k); W(.05); wcl(x,z)
    def idle(s):
        for _ in range(3):
            if not st()['idle']: break
            key('i');key('F1');wrc(*MIN);W(.05)
        key('F1')
def gasfill(gas,n=2):
    "a small box beside the hall: one to three workers; those go to the extractor"
    key('F1'); drag(*GF); wrc(*gas)
