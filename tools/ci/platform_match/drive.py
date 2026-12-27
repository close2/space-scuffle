"""Two copies of the packaged game on one computer play a match over 127.0.0.1: host "Ada", guest "Ben".

drive.py PACKAGE OUT [--minutes GAME] [--wall SECONDS] [--slow FACTOR] [--turn SECONDS] [--probe] [-- client arguments]
"""
import argparse, json, os, re, subprocess as sp, sys, threading, time
from pathlib import Path
import back, ocr
from PIL import Image
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path)
p.add_argument('--minutes', type=float, default=6); p.add_argument('--wall', type=float, default=1500); p.add_argument('--slow', type=float, default=1); p.add_argument('--turn', type=float, default=4)
p.add_argument('--rest', type=float, default=0, help='seconds in which both windows are minimised between turns; only the side at play is drawn')
p.add_argument('--probe', action='store_true'); p.add_argument('client', nargs='*'); a = p.parse_args()
OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time(); HERE = Path(__file__).parent
NAMES = dict(h='Ada', j='Ben'); GO = (1068, 601); ACC = (728, 453); procs, wins, bots, logs = {}, {}, {}, {}
def say(*x): print('%7.1f' % (time.time() - T0), *x, flush=True)
def W(s): time.sleep(s * a.slow)
def log(s): return (OUT / f'client-{s}.log').read_text(errors='replace')
def client(s):
    home = OUT / f'home-{s}'; e = dict(os.environ, RUST_BACKTRACE='1', NO_COLOR='1')
    conf = {'win': home, 'mac': home / 'Library/Application Support', 'x11': home / '.config'}[back.OS] / 'space-scuffle'; conf.mkdir(parents=True, exist_ok=True)
    if back.OS == 'win': e.update(APPDATA=str(home), LOCALAPPDATA=str(home / 'local'))
    else: e.update(HOME=str(home)); [e.pop(k) for k in list(e) if k.startswith('XDG_') or k == 'WAYLAND_DISPLAY']
    text = dict(faction='standard_automaton', name=NAMES[s], page='host' if s == 'h' else 'join')
    text.update(dict(map='maps/sunken_quarry.scmap.ron', port='7250') if s == 'h' else dict(address='127.0.0.1:7250'))
    (conf / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in text.items()) + '}')
    exe = a.package / ('space-scuffle.exe' if back.OS == 'win' else 'space-scuffle')
    c = [str(exe), '--play', '--net-record', str(OUT / f'rec-{s}')] + (['--net-host-address', '127.0.0.1:7250'] if s == 'h' else []) + a.client
    procs[s] = sp.Popen(c, cwd=a.package, env=e, stdin=sp.DEVNULL, stdout=open(OUT / f'client-{s}.log', 'wb'), stderr=sp.STDOUT)
def until(what, f, to):
    e = time.time() + to
    while time.time() < e:
        for s, q in procs.items():
            if q.poll() is not None: say('CLIENT GONE', s, q.returncode); finish(3)
        r = f()
        if r: return r
        time.sleep(.2)
    say('NEVER:', what); return None
def away(s):
    if a.rest: wins[s].minimise(); time.sleep(.5)
def shot(name, sides='hj'):
    ims = []
    for s in sides:
        try:
            ok = back.focus(wins[s]); W(.6); im = wins[s].shot(); im.save(OUT / f'{name}-{s}.png'); ims.append(im)
            say('shot', name, s, im.size, 'front' if ok else 'NOT-FRONT')
            if len(sides) > 1 and name[0] in '345': away(s)
        except Exception as x: say('shot failed', name, s, repr(x))
    return ims
def click(s, x, y):
    w = wins[s]; back.focus(w); w.move(640, 300); W(.3); w.move(x, y); W(.3); w.button(1, 1); W(.12); w.button(1, 0); W(.3)
def press(s, x, y, tries=8):
    "clicks a golden button until it is gone; how often it took"
    for n in range(1, tries + 1):
        click(s, x, y); e = time.time() + 6 * a.slow
        while time.time() < e:
            r, g, b = wins[s].shot().getpixel((x - 50, y - 14))[:3]
            if not (r > 120 and r > b + 60): say('pressed', s, (x, y), 'clicks', n); return n
            time.sleep(.3)
    say('PRESS FAILED', s, (x, y), (r, g, b))
def gold(s, x, y):
    r, g, b = wins[s].shot().getpixel((x, y))[:3]; return r > 120 and r > b + 60
def step(s, x, y, gx, gy, want=True, wait=8, tries=5):
    "clicks until the button at (gx, gy) is golden (or no longer is)"
    for n in range(1, tries + 1):
        click(s, x, y); e = time.time() + wait * a.slow
        while time.time() < e:
            time.sleep(.4)
            if gold(s, gx, gy) == want: say('step', s, (x, y), 'clicks', n); return True
    say('STEP FAILED', s, (x, y))
def ask(s, line, to=600):
    b = bots[s]; b.stdin.write(line + '\n'); b.stdin.flush(); r = b.stdout.readline().strip(); return r
def finish(code):
    for s, b in bots.items(): b.kill()
    for s, q in procs.items():
        say('exit code', s, q.poll())
        if q.poll() is None: q.kill()
    say('end', code); os._exit(code)
def desktop(n):
    try:
        if back.OS == 'mac': sp.run(['screencapture', '-x', str(OUT / f'{n}.png')])
        elif back.OS == 'win': back.ImageGrab.grab(all_screens=True).save(OUT / f'{n}.png')
    except Exception as x: say('desktop', repr(x))
if back.OS == 'mac': back.widen()
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count())
for s in 'hj':
    client(s); wins[s] = back.Win(procs[s].pid)
    if not until(f'window {s}', lambda: 'Media tier' in log(s) and wins[s].find(), 120): desktop('d-no-window'); finish(2)
    W(3); say('window', s, 'size', wins[s].size(), 'at', wins[s].org())
W(2); sw, sh = back.screen(); say('place', wins['h'].place(0, 0), wins['j'].place(80, 60))
W(1); [say(s, wins[s].find(), wins[s].size(), wins[s].org(), 'focus', back.focus(wins[s])) for s in 'hj']
desktop('d-start')
if wins['h'].size()[0] < 1280: say('the window does not fit this screen'); finish(2)
shot('0-setup')
press('h', *GO); W(1.5); shot('1-hosting', 'h'); press('j', *GO); W(2.5); shot('2-asks'); press('h', *ACC); t = time.time()
if not until('both play', lambda: all('Orders take' in log(s) for s in 'hj'), 240): desktop('d-stuck'); shot('x-stuck'); finish(2)
say('both loaded after', round(time.time() - t, 1))
def clock(s):
    back.focus(wins[s]); W(.2); return ocr.read(wins[s].shot())
def seen(s): z = clock(s); return z if z['ok'] else None
for s in 'hj':
    z = until(f'the bar of {s}', lambda: seen(s), 90); say('reads', s, z and z['raw'])
    if not z: shot('x-bar'); say('raw', clock(s))
shot('3-start')
for s in 'hj':
    e = dict(os.environ, PID=str(procs[s].pid), WID=str(wins[s].h), SIDE=s, SLOW=str(a.slow), OUT=str(OUT), PYTHONIOENCODING='utf-8')
    bots[s] = sp.Popen([sys.executable, '-u', str(HERE / 'bot.py')], env=e, cwd=HERE, stdin=sp.PIPE, stdout=sp.PIPE, stderr=open(OUT / f'bot-{s}.log', 'w'), text=True, encoding='utf-8')
start, last, lt, nshot, sent = time.time(), 0, None, 1, False
if a.rest: away('h'); away('j')
while time.time() - start < a.wall and last < a.minutes * 60:
    if a.rest: say('both minimised', a.rest, 's'); time.sleep(a.rest)
    for s in 'hj':
        t = time.time(); r = ask(s, f'turn {a.turn}'); away(s); m = re.match(r'done (\S+) (\d+) (-?\d+) (.*)', r)
        if procs[s].poll() is not None: say('CLIENT GONE', s, procs[s].poll()); finish(3)
        if m and int(m[3]) >= 0: last = max(last, int(m[3]))
        if not lt or time.time() - lt > 20 or a.rest: lt = time.time(); say(s, r, '| game per wall second %.2f' % (last / max(1, time.time() - start)))
    if last >= nshot * 60: shot(f'4-minute{nshot}'); nshot = last // 60 + 1
    if last > a.minutes * 60 - 100 and not sent:
        sent = True; say('both armies attack', ask('h', "do amove(48,48); key('F1')"), ask('j', "do amove(48,48); key('F1')"))
if a.probe: finish(0)
say('last clock', last, 'after', round(time.time() - start), 's'); shot('5-before-end')
away('h'); step('j', 1245, 12, 530, 208); shot('6-menu', 'j'); step('j', 640, 170, 530, 170); shot('7-sure', 'j'); step('j', 640, 208, 540, 322); shot('8-result', 'j'); away('j')
back.focus(wins['h']); until('the result of the host', lambda: gold('h', 540, 322), 90); shot('8-result', 'h'); desktop('d-result')
step('h', 640, 360, 1018, 587); away('h'); step('j', 640, 360, 1018, 587)
until('records', lambda: all('recorded in' in log(s) for s in 'hj'), 60)
say('records', {s: [f.name for f in (OUT / f'rec-{s}').glob('*')] for s in 'hj'})
W(3); shot('9-setup-again')
for s in 'jh': click(s, 144, 582); W(2)
for s, q in procs.items():
    try: q.wait(20)
    except sp.TimeoutExpired: say(s, 'still runs after Exit')
finish(0)
