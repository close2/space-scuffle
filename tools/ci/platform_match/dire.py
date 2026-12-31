from pm import *
BAY=[(23,9),(23,14),(23,19),(29,9),(29,14)]
RALLY=(22,25)
def gasT(s): gasfill(GT)
def gasB(s): gasfill(GB)
def bays(n):
    def f(s):
        key('F1'); wcl(*BAY[0])
        for b in BAY[1:n]: scl(*S(*b))
        ck('7'); wrc(*RALLY); key('F1')
    return f
PLAN=[]
def start():
    begin(); wbox(); ck('9'); wrc(*MIN); wcl(*HALL); ck('4'); wrc(*MIN); key('q')
    m=PM('u','q','r',100,8,[(19,3.5),(22,3.5),(25,3.5),(28,3.5),(31,3.5),(6,25),(9,25),(12,25),(3.5,22),(15,26),(33,6)],
     [(62,'e',*BAY[0],150,0),(75,'t',*GT,75,0),(105,gasT),(107,gasT),(112,'e',*BAY[1],150,0),(118,bays(1)),(140,'f',19,24,100,0),(150,'e',*BAY[2],150,0),(162,bays(2)),(172,'k',29,20,150,100),(205,bays(3)),(215,'y',18,9,125,0),(225,'t',*GB,75,0),(240,'e',*BAY[3],150,0),(262,gasB),(263,gasB),(290,bays(4)),(300,'e',*BAY[4],150,0),(350,bays(5))],
     dict(every=5,list=[('7','q',50,0,5)]),22)
    PLAN[:]=m.q; return m
def rest_plan(t0):
    return [x for x in start.__globals__['PLAN'] if x[0]>=t0]
PLAN[:]=[(75,'t',*GT,75,0),(112,'e',*BAY[1],150,0),(118,bays(1)),(136,gasT),(138,gasT),(145,'f',19,24,100,0),(150,'e',*BAY[2],150,0),(172,bays(2)),(182,'k',29,20,150,100),(205,bays(3)),(215,'y',18,9,125,0),(240,'e',*BAY[3],150,0),(250,'t',*GB,75,0),(290,bays(4)),(290,gasB),(292,gasB),(300,'e',*BAY[4],150,0),(350,bays(5))]
RM=(25,24)
def bays(n):
    def f(s):
        key('F1'); wcl(*BAY[0])
        for b in BAY[1:n]: scl(*S(*b))
        ck('7'); mrc(*RM); key('F1')
    return f
def fac(s): key('F1'); wcl(29,19); ck('8'); mrc(*RM); key('q'); key('F1')
def hang(s): key('F1'); wcl(19.5,18.5); ck('6'); mrc(20,21); key('e'); key('F1')
def lab(s): key('F1'); wcl(18,9); key('q'); key('F1')
lab.cost=100; hang.cost=100
PLAN[:]=[(60,'e',*BAY[0],150,0),(78,'t',*GT,75,0),(112,'e',*BAY[1],150,0),(125,bays(1)),(128,gasT),(130,gasT),(150,'k',29,19,150,100),(175,bays(2)),(190,'e',*BAY[2],150,0),(205,'t',*GB,75,0),(222,fac),(226,'z',19.5,18.5,150,100),(242,gasB),(244,gasB),(255,bays(3)),(262,'y',18,9,125,0),(285,hang),(300,'e',*BAY[3],150,0),(325,lab),(330,'f',24,27,100,0),(355,bays(4))]
_s=start
def start():
    m=_s(); m.q=list(PLAN0); m.wgap=17; m.units=dict(every=4,list=[('8','q',150,125,1),('7','q',50,0,4)]); m.wt=22; m.suppos=[(19,3.5),(22,3.5),(25,3.5),(28,3.5),(31,3.5),(34,6),(6,24),(9,24),(12,24),(3.5,21),(33,9),(33,12)]; return m
PLAN0=list(PLAN)
