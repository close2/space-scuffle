"""same.py: per variant and scene, how many of the 20 runs end with another checksum than base ('.' = none: the scene does not notice the rule)"""
import glob,os
S='small25 large25 twoturn stop rally rowback cross ring_short ring_long melee_open kite ramp_top ramp_mouth'.split()
rd=lambda p: dict(l.split()[1:3] for l in open(p) if len(l.split())==3 and not l.startswith('DIAG')) if os.path.exists(p) else {}
B={s:rd(f'base/{s}.log') for s in S}
print(f"{'':12}"+' '.join(f'{s[:6]:>6}' for s in S))
for v in sorted(d for d in os.listdir('.') if os.path.isdir(d) and d not in('base','scenes','p-base','minsum','openplace') and not d.startswith('assets')):
    out=[]
    for s in S:
        R=rd(f'{v}/{s}.log')
        out.append('  n/a' if len(R)<20 else ('     .' if R==B[s] else f'{sum(R[k]!=B[s].get(k) for k in R):6d}'))
    print(f'{v:12}'+' '.join(out))
