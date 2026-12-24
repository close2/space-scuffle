"""fault.py <dir>: the fault scenes. line_*: tick the heavy ('m') first attacks, its end x, line units ('i') attacking at the end and moved.
ramp_pass*: tick the last unit of the second group ('m') ends its order, first group ('a') on the ramp at tick 150, residents moved.
ramp_second: second group on the ramp / below it at the end. median/worst of the runs."""
import csv,glob,sys,math,collections,statistics as st
D=sys.argv[1]
def load(p):
    U=collections.defaultdict(list)
    for r in csv.DictReader(open(p)): U[int(r['i'])].append(r)
    return U
f=lambda r,k: float(r[k])
for sc in ('line_open','line_hall','line_move','ramp_pass0','ramp_pass','ramp_second'):
    rows=[]
    for p in sorted(glob.glob(f'{D}/{sc}-*.csv')):
        U=load(p); G=lambda g:[i for i in U if U[i][0]['g']==g]
        disp=lambda i: math.hypot(f(U[i][-1],'x')-f(U[i][0],'x'),f(U[i][-1],'y')-f(U[i][0],'y'))
        if sc.startswith('line'):
            h=G('m')[0]; R=U[h]
            att=[int(r['tick']) for r in R if r['anim']=='Attack']
            # the line as it stood when it first fired
            L=G('i'); t0=max(min([k for k,r in enumerate(U[i]) if r['anim']=='Attack'] or [len(U[i])-1]) for i in L)
            mv=[math.hypot(f(U[i][-1],'x')-f(U[i][t0],'x'),f(U[i][-1],'y')-f(U[i][t0],'y')) for i in L]
            rows.append(dict(fires_at=att[0] if att else 9999,end_x=f(R[-1],'x'),idle=int(R[-1]['idle']),line_firing=sum(U[i][-1]['anim']=='Attack' for i in L),line_moved=max(mv)))
        else:
            M=G('m'); A=G('a'); I=G('i')
            done=[next((int(r['tick']) for r in U[i] if int(r['tick'])>152 and r['idle']=='1'),9999) for i in M]
            d=dict(last_done=max(done),m_on_ramp=sum(36<=f(U[i][-1],'x')<40 for i in M),m_below=sum(f(U[i][-1],'x')<36 for i in M),
                   m_far=max(math.hypot(f(U[i][-1],'x')-(42.5 if sc=='ramp_second' else 54),f(U[i][-1],'y')-32) for i in M),
                   a_on_ramp=sum(36<=f(U[i][-1],'x')<40 for i in A),res_moved=sum(disp(i)>0.05 for i in I),res_far=max(disp(i) for i in I))
            rows.append(d)
    if rows: print(f'{sc:11}',' '.join(f'{k}:{st.median(r[k] for r in rows):.4g}/{max(r[k] for r in rows):.4g}' for k in rows[0]))
