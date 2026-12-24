"""film.py stop|kite <out.mp4>: side-by-side trace plots (positions from the simulation, drawn as discs; not game footage)"""
import csv,sys,collections,subprocess,re
from PIL import Image,ImageDraw,ImageFont
kind,out=sys.argv[1],sys.argv[2];S=36
F=ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',20);Fs=ImageFont.truetype('/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf',14)
def csvrun(p,R):
    T=collections.defaultdict(list)
    for r in csv.DictReader(open(p)): T[int(r['tick'])].append((float(r['x']),float(r['y']),float(r['r']),r['g']))
    return T
def trace(p,rad):
    T=collections.defaultdict(list)
    for l in open(p):
        if l.startswith('T '):
            a=l.split();g={'Pillar':'t','Stand':'i'}.get(a[3],'m')
            T[int(a[1])+1].append((float(a[5]),float(a[7]),0.5 if g=='t' else rad,g))
    return T
if kind=='stop':
    P=[("today's main",csvrun('main/stop-1.csv',0)),("choice",csvrun('choice/stop-1.csv',0))]
    box=(29,24,51,40);marks=[(44.0,32.0)];note="8 units sent from afar onto 36 resting friends (x = ordered point)";cues=[]
else:
    P=[("today's main",trace('tr13-main.log',1.0)),("free-places as it is",trace('tr13-edge.log',1.0)),("choice",trace('tr13-choice.log',1.0))]
    box=(19,15,36,33);marks=[];note="4 shooters (blue) ordered 6 back for 8 ticks, four times; grey = idle friends, red = enemy";cues=[40,90,140,190]
W=int((box[2]-box[0])*S);H=int((box[3]-box[1])*S);n=len(P);ticks=max(P[0][1])
ff=subprocess.Popen(['nice','-n','15','ffmpeg','-loglevel','error','-y','-f','rawvideo','-pix_fmt','rgb24','-s',f'{W*n}x{H+60}','-r','25','-i','-','-c:v','libx264','-crf','20','-pix_fmt','yuv420p','-threads','4','-movflags','+faststart',out],stdin=subprocess.PIPE)
col={'i':(150,150,150),'m':(70,130,230),'n':(70,130,230),'t':(220,70,70),'w':(200,170,60)}
for t in range(1,ticks+1):
    im=Image.new('RGB',(W*n,H+60),(24,26,30));d=ImageDraw.Draw(im)
    for k,(lab,T) in enumerate(P):
        ox=k*W
        for (x,y,r,g) in T.get(t,[]):
            cx=ox+(x-box[0])*S;cy=(y-box[1])*S+30
            if cx-r*S<ox or cx+r*S>ox+W: continue
            d.ellipse((cx-r*S,cy-r*S,cx+r*S,cy+r*S),fill=col.get(g,(150,150,150)),outline=(10,10,10))
        for (mx,my) in marks:
            cx=ox+(mx-box[0])*S;cy=(my-box[1])*S+30;d.line((cx-7,cy-7,cx+7,cy+7),fill=(255,230,0),width=2);d.line((cx-7,cy+7,cx+7,cy-7),fill=(255,230,0),width=2)
        d.rectangle((ox,0,ox+W-1,28),fill=(0,0,0));d.text((ox+8,3),lab,font=F,fill=(255,255,255))
        if k: d.line((ox,0,ox,H+60),fill=(255,255,255),width=2)
    on=any(c<=t<c+8 for c in cues)
    d.rectangle((0,H+30,W*n,H+60),fill=(0,0,0));d.text((8,H+36),f"tick {t}   {'STEP BACK ordered' if on else ''}   {note}   [trace plot of the simulation, not game footage]",font=Fs,fill=(255,230,0) if on else (220,220,220))
    ff.stdin.write(im.tobytes())
ff.stdin.close();ff.wait()
