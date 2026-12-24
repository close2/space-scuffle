"""cmp.py <variant>...: the measures of each variant that differ from base (median by over 15 % and over the least step, or the worst run by over 30 %)"""
import re,sys
def parse(v):
    M={};sc=None
    for l in open(f'{v}/M.txt'):
        l=l.rstrip()
        if l.startswith('== '): sc=l[3:]; continue
        t=l.split()
        if not t: continue
        if t[0]==v: key=sc; t=t[2:]
        else: key=t[0]+'*'; t=t[1:]
        s=' '.join(t); s=re.sub(r'(\w+) (\S+/\S+)',r'\1:\2',s)
        for k,a,b in re.findall(r'(\w+):(-?[\d.e+-]+)/(-?[\d.e+-]+)',s): M[(key,k)]=(float(a),float(b))
    return M
import os
REF=os.environ.get('REF','base')
B=parse(REF)
for v in sys.argv[1:]:
    try: M=parse(v)
    except FileNotFoundError: print(v,'no M.txt'); continue
    out={}
    for (sc,k),(a,b) in M.items():
        if (sc,k) not in B: continue
        a0,b0=B[(sc,k)]
        big=lambda x,y,f: abs(x-y)>f*max(abs(x),abs(y)) and abs(x-y)>(0.15 if k in('far','end','push','off','asp','idle_disp','idle_far','idle_dispmax','idle_disp50') else 1.5)
        if big(a,a0,0.15) or big(b,b0,0.3): out.setdefault(sc,[]).append(f'{k} {a0:.3g}/{b0:.3g}>{a:.3g}/{b:.3g}')
    print(f'## {v}'); [print(f'  {sc:11}',' | '.join(x)) for sc,x in out.items()]
