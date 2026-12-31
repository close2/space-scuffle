"""two-systems: one game on Windows and one on the Linux beside it play each other.
two.py OUT --scenes a,b --near PACKAGE HOME --far PACKAGE HOME COMMAND... ; `near` is this computer."""
import argparse, io, re, sys, threading, time, traceback
from pathlib import Path
import numpy as np
from PIL import Image
import ocr, road
from side import Side, Far
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('out', type=Path); p.add_argument('--scenes', default='linka,whole,comeback,linkb,differs'); p.add_argument('--near', nargs=2); p.add_argument('--far', nargs=2); p.add_argument('--farout', default='/root/out')
p.add_argument('--farip', default='127.0.0.1'); p.add_argument('--nearip', default='127.0.0.1'); p.add_argument('--port', type=int, default=7250); p.add_argument('--minutes', type=float, default=5.2); p.add_argument('command', nargs='*'); a = p.parse_args()
OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time(); GO = (1068, 601); N = [0]
NAME = dict(win='Zoë', lin='Jörg'); FACTION = dict(win='standard_automaton', lin='standard_swarm'); IP = dict(win=a.nearip, lin=a.farip); lock = threading.RLock()
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()), '%7.1f' % (time.time() - T0), *x, flush=True)
M = dict(win=Side(*a.near, OUT / 'win'), lin=Far(a.command, *a.far, a.farout)); OTHER = dict(win='lin', lin='win'); BOTH = ('win', 'lin')
def until(what, f, to):
    e = time.time() + to
    while time.time() < e:
        r = f()
        if r: return r
        time.sleep(.3)
    say('NEVER:', what); return None
def pic(m): return Image.open(io.BytesIO(M[m].shot())).convert('RGB')
def save(im, name): N[0] += 1; im.save(OUT / f'{N[0]:02}-{name}.png'); say('shot', f'{N[0]:02}-{name}')
def shot(name, who=BOTH, alone=True):
    for m in who:
        try:
            if M[m].poll() is not None: say('no picture of', m, ', it is gone'); continue
            if alone: M[OTHER[m]].hide()
            r = M[m].show(); time.sleep(1.5); save(pic(m), f'{name}-{m}'); r or say('   not in front')
        except Exception: say('shot failed', name, m, traceback.format_exc()[-300:])
def pair(name):
    "both windows drawn at once, the pictures side by side"
    for m in BOTH: M[m].show()
    time.sleep(6); x = [pic(m) for m in BOTH]; im = Image.new('RGB', (2570, 720), 'white'); im.paste(x[0], (0, 0)); im.paste(x[1], (1290, 0)); save(im, name + '-both')
def golds(im):
    "centres and sizes of the filled golden buttons"
    q = np.asarray(im).astype(int); m = (q[..., 0] > 120) & (q[..., 0] > q[..., 2] + 60); out = []
    for y in range(m.shape[0]):
        for x0, x1 in spans(m[y]):
            if x1 - x0 < 90: continue
            for g in out:
                if g[3] >= y - 14 and (abs(g[0] - x0) < 14 or abs(g[1] - x1) < 14): g[3] = y; g[4] += 1; g[0] = min(g[0], x0); g[1] = max(g[1], x1); break
            else: out.append([x0, x1, y, y, 1])
    return [((g[0] + g[1]) // 2, (g[2] + g[3]) // 2, g[1] - g[0], g[3] - g[2]) for g in out if 22 <= g[3] - g[2] <= 56 and g[4] > 8]
def spans(r):
    d = np.diff(np.concatenate(([0], r.astype(int), [0]))); out = []
    for x0, x1 in zip(np.flatnonzero(d == 1), np.flatnonzero(d == -1)):
        if out and x0 - out[-1][1] <= 16: out[-1][1] = x1
        else: out.append([x0, x1])
    return out
def gold_at(m, x, y): return next((g for g in golds(pic(m)) if g[2] > 150 and abs(g[0] - x) <= g[2] // 2 and abs(g[1] - y) <= g[3] // 2 + 3), None)
def step(m, x, y, test, what, wait=10, tries=5):
    for n in range(1, tries + 1):
        M[m].click(x, y)
        if until_quiet(test, wait): say('step', m, what, 'clicks', n); return True
    say('STEP FAILED', m, what); shot('x-' + what.replace(' ', '-'), (m,)); return False
def until_quiet(f, to):
    e = time.time() + to
    while time.time() < e:
        time.sleep(.3)
        if f(): return True
def clock(m):
    M[OTHER[m]].hide(); M[m].show(); time.sleep(1); z = ocr.read(pic(m)); return z['t'] if z['ok'] else None
def clocks(): return {m: clock(m) for m in BOTH}
def run(secs):
    "both windows minimised, so that the match goes at its own speed"
    for m in BOTH: M[m].hide()
    time.sleep(secs)
def journal(m, tag, n=30):
    L = M[m].logs(); t = L[max(L)].splitlines() if L else ['NO FILE']; say('JOURNAL', tag, m, list(L))
    for l in [l for l in t if ('journal' in l or 'ended' in l or 'ERROR' in l) and 'a picture took' not in l][-n:]: say('   |', l[11:19], l[27:330])
def tell(m): return M[m].text()
def keep(tag):
    for m in BOTH:
        for n, b in M[m].files().items():
            f = OUT / 'kept' / tag / m / n; f.parent.mkdir(parents=True, exist_ok=True); f.write_bytes(b)
        say('kept', tag, m, [n for n in M[m].files() if n.endswith('.sslog')])
def launch(m, role=None, address='', page=True):
    if role: M[m].fresh(dict(faction=FACTION[m], name=NAME[m], page=role, **(dict(map='maps/twin_terraces.scmap.ron', port=str(a.port)) if role == 'host' else dict(address=address))))
    b = time.time(); M[m].start()
    if not until('window ' + m, lambda: M[m].poll() is None and M[m].ready(), 180): say(tell(m)[-1500:]); raise RuntimeError('no window on ' + m)
    time.sleep(2); M[m].place(); say('START', m, role or 'again', 'window after %.1f s' % (time.time() - b))
def new():
    for m in BOTH: M[m].kill()
    time.sleep(1)
def linked(m): return 'Orders take' in tell(m)
def link(host, address=None, tag='', expect=True):
    "the two games meet: host waits, guest asks, host accepts"
    g = OTHER[host]; new(); launch(host, 'host'); launch(g, 'join', address or f'{IP[host]}:{a.port}'); say('LINK', tag, 'host', host, 'guest', g, 'direct' if not address else 'through the road')
    until('start screen', lambda: M[host].show() is not None and gold_at(host, *GO), 60); step(host, *GO, lambda: not gold_at(host, *GO), 'Host'); shot(tag + '-waiting', (host,)); M[host].hide()
    until('start screen', lambda: M[g].show() is not None and gold_at(g, *GO), 60); step(g, *GO, lambda: not gold_at(g, *GO), 'Join', 10, 5 if expect else 1); time.sleep(2)
    M[g].hide(); M[host].show(); ask = lambda: next((x for x in golds(pic(host)) if 250 < x[1] < 530 and x[0] < 940), None); q = until('the question to the host', ask, 40 if expect else 15); shot(tag + '-asked', (host, g))
    if not q: return False
    M[g].hide(); step(host, q[0], q[1], lambda: linked(host) or not ask(), 'Accept'); t = time.time(); until('the link', lambda: linked(host) and linked(g), 40)
    for m in BOTH: M[m].hide()
    if not until('both worlds', lambda: all('A match begins' in tell(m) for m in BOTH), 200): shot(tag + '-x-no-world'); raise RuntimeError('no world')
    say('MATCH', tag, 'both worlds %.0f s after Accept' % (time.time() - t)); c = until('the clocks go', lambda: (lambda c: c if all(x is not None and x >= 3 for x in c.values()) else None)(clocks()), 300); say('clocks', c); return True
def big(m): return next((g for g in golds(pic(m)) if g[2] > 200 and abs(g[0] - 640) < 30 and g[1] < 240), None)
def give_up(m, tag):
    M[OTHER[m]].hide(); M[m].show(); time.sleep(1); step(m, 1245, 12, lambda: [g for g in golds(pic(m)) if 150 < g[1] < 230 and g[2] > 200 and abs(g[0] - 640) < 30], 'menu', 40, 3); y = big(m)[1]
    step(m, 640, y - 38, lambda: (big(m) or (0, y))[1] < y - 20, 'surrender', 40, 3); y = big(m)[1]; step(m, 640, y + 38, lambda: not big(m), 'Yes', 40, 3)
def ends(tag):
    r = until('both results', lambda: all('The match is over' in tell(m) for m in BOTH), 120); say(tag, 'RESULT on both' if r else 'NO RESULT on both'); time.sleep(3); shot(tag + '-END'); closed(tag)
def closed(tag):
    for m in BOTH:
        if M[m].poll() is None: M[m].close(); say('closed', m, 'code', M[m].wait(30))
    for m in BOTH: journal(m, tag)
    for m in BOTH: say(tag, m, 'lines about games that differ:', [l[:200] for l in tell(m).splitlines() if re.search('no longer agree|desync|differ', l)], 'warnings', [l[27:230] for l in tell(m).splitlines() if re.search(' WARN | ERROR |panick', l) and not re.search('winit|bevy_render::renderer', l)][:12], 'delays of orders', [int(x) for x in re.findall(r'take effect after (\d+)', tell(m))])
def pause(m, tag, on):
    "the button at the top right, which changes its word"
    f = lambda: np.asarray(pic(m).convert('L').crop((1142, 4, 1200, 20))).astype(int)
    M[OTHER[m]].hide(); M[m].show(); time.sleep(2); x = f(); M[m].click(1170, 12); M[m].move(900, 400); say('PAUSE' if on else 'RESUME', m, 'word changed' if until_quiet(lambda: np.abs(f() - x).mean() > 4, 25) else 'NO CHANGE')
def mine():
    "all workers of each side to the minerals, so that both sides trade orders and earn"
    for m, at in (('win', None), ('lin', None)): 
        host = 'side 0 (this player' in tell(m) or '(this player, side 0)' in tell(m); M[OTHER[m]].hide(); M[m].show(); time.sleep(2); M[m].key('i', 'ctrl'); time.sleep(1); M[m].click(*((474, 211) if host else (646, 392)), b=3, slow=.8); time.sleep(1); M[m].hide()
def linka():
    "Windows hosts, straight; each side pauses once; the Linux player gives up"
    link('win', tag='linka'); mine(); run(15); pause('win', 'a', True); time.sleep(4); pair('linka-paused-by-win'); c = clocks(); time.sleep(15); say('clocks in the pause', c, 'and 15 s later', clocks()); pause('win', 'a', False); run(10); say('clocks', clocks())
    pause('lin', 'a', True); time.sleep(4); pair('linka-paused-by-lin'); say('clocks', clocks()); pause('lin', 'a', False); run(10); say('clocks', clocks()); give_up('lin', 'linka'); ends('linka'); keep('linka')
def linkb():
    "Linux hosts, straight; short; the Windows player gives up"
    link('lin', tag='linkb'); run(15); pair('linkb-running'); say('clocks', clocks()); give_up('win', 'linkb'); ends('linkb'); keep('linkb')
ROAD = [None]
def back_in(m, tag):
    M[m].kill(); say('KILLED', m); journal(m, tag + '-before', 6); o = OTHER[m]; M[o].show(); time.sleep(8); shot(tag + '-waits', (o,)); M[o].hide(); launch(m)
    g = until('the offer', lambda: M[m].show() is not None and next((g for g in golds(pic(m)) if g[2] > 200 and g[1] < 560 and g[0] < 1000), None), 60); time.sleep(1); shot(tag + '-offer', (m,)); b = time.time()
    if not g: return say('NOT OFFERED')
    step(m, g[0], g[1], lambda: 'Look' in '' or not gold_at(m, g[0], g[1]), 'Back into the match'); M[m].hide(); r = until('plays again', lambda: 'back in its match' in tell(m), 240); say('BACK' if r else 'NOT BACK', m, 'after %.1f s' % (time.time() - b)); run(8); shot(tag + '-back'); say('clocks', clocks())
def comeback():
    "Linux hosts through a road that is cut for 20 s; then each side is killed once and comes back; Windows gives up"
    ROAD[0] = r = road.Road(['127.0.0.1'], a.port + 1, (IP['lin'], a.port), OUT / 'road.csv'); link('lin', f'127.0.0.1:{a.port + 1}', 'comeback'); mine(); run(20)
    r.go(None); say('CUT'); b = time.time(); time.sleep(10); shot('cut'); time.sleep(max(0, 20 - time.time() + b)); r.go('127.0.0.1'); say('MENDED after %.1f s' % (time.time() - b)); run(8); shot('mended'); say('clocks', clocks())
    back_in('win', 'killed-win'); run(20); back_in('lin', 'killed-lin'); run(15); give_up('win', 'comeback'); ends('comeback'); keep('comeback')
ARMY = dict(win='(slug: "pulse_bot", count: 18), (slug: "rhino_beetle", count: 4), (slug: "railgun_crawler", count: 4),', lin='(slug: "razor_mantis", count: 16), (slug: "mortar_stag", count: 6), (slug: "thorn_viper", count: 4),'); LOAD = 'catalog/start_loadouts.ron'
def arm(m, on): M[m].edit(LOAD, [f'slug: "{f}"' for f in FACTION.values()], ['\n' + x for x in ARMY.values()]) if on else M[m].edit(LOAD)
def differs():
    "a control: the armies are in the files of Windows alone, so the games must refuse each other, both ways round"
    arm('win', True)
    for h in BOTH: say('A CHANGED GAME IS LET IN' if link(h, tag=f'differs-{h}-hosts', expect=False) else 'refused as it should be, host ' + h); closed('differs')
    arm('win', False)
MAP = dict(mid=(90, 632), win=None, lin=None)
def corners(): "slot 0 starts at cell (46, 7), slot 1 at (25, 64), of 72 by 72"; return dict(h=(113, 562), j=(67, 695))
def army(tag, f=0, at=None):
    "all fighters of each side attack towards a place on the minimap"
    for m in BOTH:
        M[OTHER[m]].hide(); M[m].show(); time.sleep(2); M[m].key('F5'); time.sleep(1); M[m].key('q'); time.sleep(1); M[m].click(*(at or MAP['mid']), slow=.8); time.sleep(1)
        if tag: shot(f'{tag}-army', (m,))
        M[m].hide()
def whole():
    "armies of two factions fight in the middle, then the rest goes for the other's hall, until one side has nothing left"
    for m in BOTH: arm(m, True)
    link('win', tag='whole'); mine(); b = time.time(); t0 = clock('win'); army('whole'); run(12); pair('whole-fight'); c = 0
    for n, at in enumerate([(80, 610), (100, 650), (75, 640), (90, 632)] * 9):
        run(40); c = clock('win') or c; say('clock', c, 'after', '%.0f s of real time' % (time.time() - b + (t0 or 0)))
        if c >= a.minutes * 60 or any('The match is over' in tell(m) for m in BOTH): break
        army('', at=at)
    k = corners()
    for n in range(14):
        if any('The match is over' in tell(m) for m in BOTH): break
        for m, at in (('win', k['j']), ('lin', k['h'])): M[OTHER[m]].hide(); M[m].show(); time.sleep(2); M[m].key('F5'); time.sleep(1); M[m].key('q'); time.sleep(1); M[m].click(*at, slow=.8); time.sleep(1); M[m].key('F5', h=.08); M[m].key('F5', h=.08); time.sleep(3); shot(f'whole-storm{n}', (m,)); M[m].hide()
        run(20)
    else: say('NO END by the fight; the Linux player gives up'); give_up('lin', 'whole')
    ends('whole'); keep('whole')
    for m in BOTH: arm(m, False)
def shell():
    f = OUT / 'cmd'; say('shell')
    while True:
        if f.exists():
            time.sleep(.1); c = f.read_text(); f.unlink()
            try: exec(c, globals())
            except Exception: say('ERR', traceback.format_exc())
            say('#done')
        time.sleep(.2)
I = {m: M[m].about() for m in BOTH}
for m in BOTH: say('SYSTEM', m, I[m][0]); print(I[m][1], I[m][2] if not I[m][1] else '', flush=True)
say('CONTENT IDENTITY equal:', I['win'][1] == I['lin'][1] and len(I['win'][1]) > 20)
for name in a.scenes.split(','):
    say('SCENE', name)
    try: globals()[name]()
    except Exception:
        say('ERROR in', name, traceback.format_exc()); shot('x-error')
        try: closed('x-' + name); keep('x-' + name)
        except Exception: say('and', traceback.format_exc()[-300:])
new(); say('end')
