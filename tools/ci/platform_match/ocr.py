"Reads the bar at the top of a match."
import os,re,numpy as np
Z=np.load(os.path.join(os.path.dirname(os.path.abspath(__file__)),'glyphs.npz')); T=[(str(n),Z['g%d'%i],int(k)) for i,(n,k) in enumerate(zip(Z['names'],Z['widths']))]
DG=[t for t in T if t[0].isdigit()]
def seg(im):
    a=np.asarray(im.convert('RGB').crop((0,4,560,22))).astype(float).max(2)-60; a[a<0]=0; on=(a>50).any(0); out=[];x=0
    while x<len(on):
        if on[x]:
            s=x
            while x<len(on) and on[x]: x+=1
            out.append((s,x))
        else:x+=1
    return a,out
def one(a,s,e,S):
    m=max(a[:,s:e].max(),1); b=(1e9,'?',e)
    for ch,t,w in S:
        g=a[:,s:min(s+w,e)]/m; c=t[:,:w].copy(); c[:,:g.shape[1]]-=g; b=min(b,(np.abs(c).sum()/w,ch,s+w))
    return b
def gl(a,s,e):
    if e-s<=11:
        m=max(a[:,s:e].max(),1); b=(1e9,'?')
        for ch,t,w in T:
            c=t.copy(); g=a[:,s:e]/m; c[:,:e-s]-=g; b=min(b,(np.abs(c).sum()+2*abs(w-e+s),ch))
        return b[1]
    o=''
    while e-s>2: _,ch,s=one(a,s,e,DG); o+=ch
    return o
def read(im):
    a,o=seg(im); st='';p=None
    for s,e in o:
        if p is not None and s-p>7: st+='  '
        elif p is not None and s-p>3: st+=' '
        p=e; st+=gl(a,s,e)
    m=re.search(r'^M\S* +(\d+) +G\D*(\d+) +[SG]\D*?(\d+)(\D5)? */ *(\d+) +(\d+) ?: ?(\d) ?(\d)(.*)',st)
    if not m: return dict(raw=st,ok=False,m=0,g=0,s=0,cap=0,t=-1,idle=0)
    return dict(raw=st,ok=True,m=int(m[1]),g=int(m[2]),s=int(m[3])+(.5 if m[4] else 0),cap=int(m[5]),t=int(m[6])*60+int(m[7]+m[8]),idle=3 if len(m[9])>5 else 0)
