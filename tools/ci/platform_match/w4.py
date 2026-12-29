"""windows-4: words of the first load, the waiting host, two moves of the host, a comeback, the last buildings. w4.py PACKAGE OUT --scenes a,b"""
import argparse, os, re, shutil, subprocess as sp, sys, threading, time
from pathlib import Path
import back, ocr, tap4 as tap
import numpy as np
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path)
p.add_argument('--scenes', default='f2,ipv6,crash,late'); p.add_argument('--slow', type=float, default=1); p.add_argument('--quick', action='store_true')
p.add_argument('--rounds', type=int, default=4); p.add_argument('--idle', type=float, default=60); p.add_argument('--weak', action='store_true'); p.add_argument('--port', type=int, default=7250); p.add_argument('--map', default='twin_terraces'); p.add_argument('client', nargs='*'); a = p.parse_args(); SC = a.scenes.split(',')
OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time()
NAMES = dict(h='Ada', j='Ben'); GO = (1068, 601); SPOT = (620, 280); procs, wins, runs, mark = {}, {}, dict(h=0, j=0), dict(h=0, j=0)
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()) + '.%03d' % (time.time() % 1 * 1000), '%7.1f' % (time.time() - T0), *x, flush=True)
def W(s): time.sleep(s * a.slow)
def log(s): return (OUT / f'client-{s}{runs[s]}.log').read_text(encoding='utf-8', errors='replace')
def client(s, address=None, extra=()):
    home = OUT / f'home-{s}{ROUND[0]}'; e = dict(os.environ, RUST_BACKTRACE='1', NO_COLOR='1'); runs[s] += 1; mark[s] = 0
    conf = {'win': home, 'mac': home / 'Library/Application Support', 'x11': home / '.config'}[back.OS] / 'space-scuffle'
    if back.OS == 'win': e.update(APPDATA=str(home), LOCALAPPDATA=str(home / 'local'))
    else: e.update(HOME=str(home)); [e.pop(k) for k in list(e) if k.startswith('XDG_') or k == 'WAYLAND_DISPLAY']
    if address or s == 'h':
        conf.mkdir(parents=True, exist_ok=True); text = dict(faction='standard_automaton', name=NAMES[s], page='host' if s == 'h' else 'join')
        text.update(dict(map=f'maps/{a.map}.scmap.ron', port=str(a.port)) if s == 'h' else dict(address=address))
        (conf / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in text.items()) + '}')
    exe = a.package / ('space-scuffle.exe' if back.OS == 'win' else 'space-scuffle')
    c = [str(exe), '--play', '--net-record', str(OUT / f'rec-{s}')] + a.client + list(extra)
    procs[s] = sp.Popen(c, cwd=a.package, env=e, stdin=sp.DEVNULL, stdout=open(OUT / f'client-{s}{runs[s]}.log', 'wb'), stderr=sp.STDOUT)
    w = back.Win(procs[s].pid); wins[s] = w
    if not until(f'window {s}', lambda: 'Settings are kept' in log(s) and w.find(), 180): desktop('d-no-window'); finish(2)
    W(3); w.place(*((0, 0) if s == 'h' else SPOT)); W(1); say('window', s, 'size', w.size(), 'at', w.org(), 'focus', back.focus(w))
def finish(code):
    for s, q in procs.items():
        if q.poll() is None: q.kill(); say('killed at the end', s)
        else: say('exit code', s, q.returncode)
    say('end', code); os._exit(code)
def until(what, f, to, gone=True):
    e = time.time() + to * max(1, a.slow)
    while time.time() < e:
        for s, q in procs.items():
            if gone and q.poll() is not None: say('CLIENT GONE', s, q.returncode); finish(3)
        r = f()
        if r: return r
        time.sleep(.2)
    say('NEVER:', what); return None
def desktop(n):
    try:
        if back.OS == 'win': back.ImageGrab.grab(all_screens=True).save(OUT / f'{n}.png')
    except Exception as x: say('desktop', repr(x))
def rest(s): wins[s].minimise(); say('MINIMISED', s)
def draw(s): r = back.focus(wins[s]); say('SHOWN', s, 'front' if r else 'NOT-FRONT')
nshot = [0]; ROUND = ['']
def shot(name, sides='hj'):
    for s in sides:
        try:
            ok = back.focus(wins[s]); W(.8); nshot[0] += 1; wins[s].shot().save(OUT / f'{nshot[0]:02}-{name}-{s}.png'); say('shot', f'{nshot[0]:02}-{name}', s, 'front' if ok else 'NOT-FRONT')
        except Exception as x: say('shot failed', name, s, repr(x))
def golds(im):
    "centres and sizes of the filled golden buttons"
    q = np.asarray(im.convert('RGB')).astype(int); m = (q[..., 0] > 120) & (q[..., 0] > q[..., 2] + 60); out = []
    rows = [(y, x0, x1) for y in range(m.shape[0]) for x0, x1 in spans(m[y]) if x1 - x0 >= 90]
    for y, x0, x1 in rows:
        for g in out:
            if g[3] >= y - 14 and abs(g[0] - x0) < 14 or g[3] >= y - 14 and abs(g[1] - x1) < 14: g[3] = y; g[4] += 1; g[0] = min(g[0], x0); g[1] = max(g[1], x1); break
        else: out.append([x0, x1, y, y, 1])
    return [((g[0] + g[1]) // 2, (g[2] + g[3]) // 2, g[1] - g[0], g[3] - g[2]) for g in out if 22 <= g[3] - g[2] <= 56 and g[4] > 8]
def spans(r):
    d = np.diff(np.concatenate(([0], r.astype(int), [0]))); out = []
    for x0, x1 in zip(np.flatnonzero(d == 1), np.flatnonzero(d == -1)):
        if out and x0 - out[-1][1] <= 16: out[-1][1] = x1      # a letter stands in between
        else: out.append([x0, x1])
    return out
def click(s, x, y):
    w = wins[s]; back.focus(w); w.move(640, 300); W(.3); w.move(x, y); W(.3); w.button(1, 1); W(.12); w.button(1, 0); W(.3)
def gold_at(s, x, y):
    for g in golds(wins[s].shot()):
        if g[2] > 150 and abs(g[0] - x) <= g[2] // 2 and abs(g[1] - y) <= g[3] // 2 + 3: return g
def step(s, x, y, test, what, wait=8, tries=6):
    "clicks until test() holds"
    for n in range(1, tries + 1):
        click(s, x, y); e = time.time() + wait * max(1, a.slow)
        while time.time() < e:
            time.sleep(.3)
            if test(): say('step', s, what, 'clicks', n); return True
    say('STEP FAILED', s, what); shot('x-' + what.replace(' ', '-'), s)
def type_address(s, text):
    w = wins[s]; click(s, 640, 333); W(2); [(w.key('BackSpace', d), time.sleep(.05)) for _ in range(26) for d in (1, 0)]; W(1.5); shot('erased', s)
    if back.OS == 'x11': sp.run(['xdotool', 'type', '--delay', '120', text])
    else:
        for c in text:
            v = back.u.VkKeyScanW(back.ctypes.c_wchar(c)); shift = v >> 8 & 1
            if shift: w.key('shift', 1); time.sleep(.08)
            w.key(c, 1); time.sleep(.08); w.key(c, 0); time.sleep(.08)
            if shift: w.key('shift', 0); time.sleep(.08)
    W(2); say('typed', text)
def clock(s):
    back.focus(wins[s]); W(.3); z = ocr.read(wins[s].shot()); return z['t'] if z['ok'] else None
def fresh(s): return log(s)[mark[s]:]
def play(again=None):
    "from both setup screens into a match"
    for s in 'hj': mark[s] = len(log(s))
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(1.5); shot('hosting', 'h')
    if not step('j', *GO, lambda: not gold_at('j', *GO), 'Join', tries=2 if again else 6) and again:
        say('THE TYPED ADDRESS WAS NOT TAKEN: started again with it in settings.ron'); procs.pop('j').kill(); W(2); client('j', again); step('j', *GO, lambda: not gold_at('j', *GO), 'Join')
    W(2.5); shot('asks', 'j')
    for attempt in range(1, 5):
        for s in 'hj': mark[s] = len(log(s))
        back.focus(wins['h']); g = until('the question to the host', lambda: [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and not gold_at('h', *GO)], 60)
        shot('question', 'h')
        if not g: desktop('d-no-question'); finish(2)
        t = time.time(); step('h', g[0][0], g[0][1], lambda: 'Orders take' in fresh('h') or not gold_at('h', g[0][0], g[0][1]), 'Accept')
        if not until('both agree', lambda: all('Orders take' in fresh(s) for s in 'hj'), 100): desktop('d-stuck'); shot('x-stuck'); finish(2)
        back.focus(wins['j']); end = until('the guest plays or is thrown out', lambda: 'plays' if clock('j') is not None else 'lost' if gold_at('j', *GO) else None, 240)
        if end == 'plays': break
        say('LOST WHILE LOADING, attempt', attempt, end, 'after', round(time.time() - t), 's'); shot('lost-loading')
        step('j', *GO, lambda: not gold_at('j', *GO), 'Join'); W(2)
    say('the guest sees the match after', round(time.time() - t, 1), 's, attempt', attempt)
    if until('the bar of h', lambda: clock('h') is not None, 150) is None: desktop('d-no-bar'); shot('x-no-bar'); finish(2)
    say('both bars read after', round(time.time() - t, 1), 's')
def hidden_times():
    for s in 'hj':
        for l in log(s).splitlines():
            if 'The window is' in l: say('  log', s, l[:27], 'hidden' if 'is hidden' in l else 'drawn')
def phase(name, secs, t):
    if a.quick: secs = min(secs, 25)
    n0 = t.now(); m = []
    while time.time() < n0['t'] + secs: time.sleep(10); m.append(t.now())
    n1 = m[-1]; d = n1['t'] - n0['t']
    say('PHASE', name, '%.0f s: ticks per second h %.1f j %.1f; datagrams per second h %.1f j %.1f; countdowns %d; unread %d' % (d, (n1['h'] - n0['h']) / d, (n1['j'] - n0['j']) / d, (n1['gh'] - n0['gh']) / d, (n1['gj'] - n0['gj']) / d, n1['c'] - n0['c'], n1['x'] - n0['x']),
        '| each 10 s:', ' '.join('%.0f' % ((y['h'] - x['h']) / (y['t'] - x['t'])) for x, y in zip([n0] + m, m)))
def mine(s):
    "a box round the six workers and a right click on the minerals of Twin Terraces, from the first view"
    w = wins[s]; back.focus(w); W(1); rest('j' if s == 'h' else 'h'); (x, y, x2, y2), m = ((600, 180, 810, 235), (698, 156)) if s == 'h' else ((640, 435, 880, 485), (760, 510))
    for n in range(1, 7):      # a sign of waiting may lie over the workers
        w.move(x, y); W(1); w.button(1, 1); W(1); w.move((x + x2) // 2, (y + y2) // 2); W(1); w.move(x2, y2); W(1); w.button(1, 0); W(4)
        if np.asarray(w.shot().crop((190, 560, 350, 710)).convert('L')).mean() > 25: say('chosen after', n); break
    shot('chosen', s); w.move(*m); W(.5); w.button(3, 1); W(.3); w.button(3, 0); W(1); say('sent to mine', s)
def surrender(kill=None):
    "Ben gives the match up; `kill`: his program is ended as soon as the click has been taken"
    rest('h'); draw('j'); W(2)
    step('j', 1245, 12, lambda: gold_at('j', 640, 170) or gold_at('j', 640, 208), 'menu', wait=25); shot('menu', 'j')
    g = golds(wins['j'].shot()); say('golden in the menu', g)
    step('j', 640, 170, lambda: gold_at('j', 640, 170) and not gold_at('j', 640, 208), 'Surrender', wait=25); shot('sure', 'j')
    if kill:
        n = kill.j.other; w = wins['j']; back.focus(w); w.move(640, 300); W(.5); w.move(640, 208); W(1)
        for tries in range(8):
            w.button(1, 1); time.sleep(.15); w.button(1, 0); e = time.time() + 15
            while time.time() < e and kill.j.other == n: time.sleep(.001)
            if kill.j.other != n: break
        procs['j'].kill(); say('KILLED j as its surrender went out' if kill.j.other != n else 'KILLED j, NO SURRENDER SEEN', 'clicks', tries + 1); return
    step('j', 640, 208, lambda: 'recorded in' in fresh('j') or not gold_at('j', 640, 170), 'Yes, surrender', wait=30)
def results():
    until('the result of the guest', lambda: back.focus(wins['j']) and any(250 < g[1] < 530 for g in golds(wins['j'].shot())), 90); W(6); shot('result', 'j'); rest('j')
    until('the result of the host', lambda: back.focus(wins['h']) and any(250 < g[1] < 530 for g in golds(wins['h'].shot())), 90); W(1); shot('result', 'h')
def to_setup():
    for s in 'hj':
        wins['j' if s == 'h' else 'h'].minimise(); back.focus(wins[s]); W(1); step(s, 640, 360, lambda: gold_at(s, *GO), 'Match setup', wait=25)
def sample():
    try: import psutil
    except ImportError: return say('no psutil')
    f = open(OUT / 'load.csv', 'w'); f.write('utc,cpu_all,mem_free_mb,cpu_h,rss_h,cpu_j,rss_j\n'); seen = {}
    while True:
        row = [time.strftime('%H:%M:%S', time.gmtime()), '%.0f' % psutil.cpu_percent(), str(psutil.virtual_memory().available >> 20)]
        for s in 'hj':
            try:
                q = procs[s]; x = seen.get(q.pid) or seen.setdefault(q.pid, psutil.Process(q.pid)); row += ['%.0f' % x.cpu_percent(), str(x.memory_info().rss >> 20)]
            except Exception: row += ['', '']
        f.write(','.join(row) + '\n'); f.flush(); time.sleep(5)
def leave():
    for s in 'jh':
        if procs[s].poll() is None: back.focus(wins[s]); W(1); click(s, 144, 601); W(2)
    for s, q in procs.items():
        try: say('left', s, 'code', q.wait(30))
        except sp.TimeoutExpired: say(s, 'still runs after Exit')
def shaders():
    "the system's own store of compiled shaders, which no home directory of ours moves"
    if back.OS != 'win': return
    d = Path(os.environ['USERPROFILE']) / 'AppData/Local/D3DSCache'; f = [x for x in d.rglob('*') if x.is_file()] if d.exists() else []
    say('D3DSCache holds', len(f), 'files,', sum(x.stat().st_size for x in f), 'bytes; erased'); shutil.rmtree(d, ignore_errors=True)
def longest(side, t0, t1):
    "the longest time without a datagram of this side between t0 and t1, and when it began after t0"
    g = [(min(b, t1) - max(a, t0), max(a, t0) - t0) for a, b in side.gaps + [(side.last or t0, time.time())] if b > t0 and a < t1]
    return max(g, default=(0, 0))
def first_match(n, front):
    "both programs new, with empty homes; from Accept to the first tick, with the screen every 5 s and nothing else touched"
    for s in list(procs): wins.pop(s, None); q = procs.pop(s); q.kill(); q.wait()
    W(3); shaders(); ROUND[0] = f'-{n}'; client('h'); client('j', f'127.0.0.1:{a.port + 1}'); t.guest = None; t.j.__init__(); t.h.__init__()
    for s in 'hj': mark[s] = 0
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(1); step('j', *GO, lambda: not gold_at('j', *GO), 'Join'); W(2)
    back.focus(wins['h']); g = until('the question to the host', lambda: [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and not gold_at('h', *GO)], 60)
    if not g: desktop(f'd-{n}-no-question'); finish(2)
    t0 = time.time(); step('h', g[0][0], g[0][1], lambda: 'Orders take' in log('h') or not gold_at('h', g[0][0], g[0][1]), 'Accept')
    back.focus(wins[front], 1); say('ROUND', n, 'accepted; in front', front); nxt = 0; told = set()
    while time.time() < t0 + 200:
        for s, q in procs.items():
            if q.poll() is not None: say('CLIENT GONE', s, q.returncode); finish(3)
        for s, side in (('h', t.h), ('j', t.j)):
            if side.ready and s not in told: told.add(s); say('ROUND', n, s, 'has loaded, %.1f s after Accept' % (side.ready - t0))
        if len(told) == 2 and t.h.turns and t.j.turns: break
        if time.time() > t0 + 20 and gold_at('j', *GO): say('ROUND', n, 'LOST WHILE LOADING after %.0f s' % (time.time() - t0)); break
        if time.time() >= nxt: desktop(f'load-{n}-{time.time() - t0:03.0f}'); nxt = time.time() + 5
        time.sleep(.1)
    t1 = time.time(); ok = len(told) == 2 and bool(t.h.turns and t.j.turns)
    for s, side in (('h', t.h), ('j', t.j)): x = longest(side, t0, t1); say('ROUND', n, s, 'longest silence %.1f s, from %.1f s after Accept; all over 2 s:' % x, ' '.join('%.1f+%.1f' % (p - t0, q - p) for p, q in side.gaps if q > t0))
    say('ROUND', n, 'STARTED' if ok else 'NOT STARTED', '%.1f s after Accept' % (t1 - t0)); desktop(f'load-{n}-end')
    if not ok: shot(f'r{n}-not-started'); return False
    for s in 'jh': say('clock', s, until('the bar of ' + s, lambda: clock(s) is not None, 150) and clock(s), '%.1f s after Accept' % (time.time() - t0))
    W(4); rest('j'); shot(f'r{n}-opening', 'h'); rest('h'); shot(f'r{n}-opening', 'j'); draw('h'); return True
def crash():
    say('sent to mine'); mine('h'); rest('h'); rest('j'); time.sleep(15 if a.quick else 40); draw('j'); say('clock j', clock('j')); shot('before-crash', 'j'); procs['j'].kill(); procs['j'].wait(); say('KILLED j')
    draw('h'); time.sleep(12); shot('partner-gone', 'h'); rest('h'); del procs['j']; client('j')
    until('the offer', lambda: any(250 < g[1] < 530 and g[2] > 150 for g in golds(wins['j'].shot())), 60); W(2); shot('offer', 'j')
    g = [x for x in golds(wins['j'].shot()) if 250 < x[1] < 530]
    if not g: return say('NO OFFER')
    x = g[0]; t1 = time.time(); step('j', x[0], x[1], lambda: not gold_at('j', x[0], x[1]), 'Back into the match'); shot('coming-back', 'j'); shot('partner-coming', 'h'); rest('h'); rest('j')
    until('the guest plays again', lambda: 'Orders take' in log('j'), 240); say('back after', round(time.time() - t1), 's'); shot('back', 'j')
    c0 = until('a clock', lambda: clock('j'), 60); rest('h'); rest('j'); time.sleep(20 if a.quick else 40); draw('j'); say('AFTER THE CRASH clock j from', c0, 'to', clock('j')); shot('back-later')
def notes():
    for f in sorted(OUT.glob('client-*.log')):
        for l in f.read_text(encoding='utf-8', errors='replace').splitlines():
            if re.search(r' WARN | ERROR |unapproved|panic', l): say('  note', f.name, l[:300])
def loads():
    "both programs new; host waits; guest asks through the relay"
    shaders(); client('h'); client('j', f'127.0.0.1:{a.port + 1}'); shot('setup')
def accept():
    back.focus(wins['h']); g = until('the question to the host', lambda: [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and not gold_at('h', *GO)], 60)
    if not g: shot('x-no-question'); finish(2)
    shot('question', 'h'); step('h', g[0][0], g[0][1], lambda: 'Orders take' in log('h') or not gold_at('h', g[0][0], g[0][1]), 'Accept'); return time.time()
def press(s, k, n=1, h=.12, g=.25):
    w = wins[s]
    for _ in range(n): w.key(k, 1); time.sleep(h * a.slow); w.key(k, 0); time.sleep(g * a.slow)
def sync(s, n=2):
    "until the window has drawn n more pictures: it answers the system between two of them"
    if back.OS != 'win': return time.sleep(2)
    import ctypes as c; f = back.u.SendMessageTimeoutW; q = c.c_size_t(); f.argtypes = [back.wt.HWND, c.c_uint, c.c_size_t, c.c_size_t, c.c_uint, c.c_uint, c.c_void_p]
    for _ in range(n): f(wins[s].h, 0, 0, 0, 0, 20000, c.byref(q)); time.sleep(.3)
def combo(s, m, k):
    w = wins[s]; w.key(m, 1); sync(s); w.key(k, 1); sync(s); w.key(k, 0); sync(s); w.key(m, 0); sync(s)
def look(s, name):
    "one window drawn alone, a picture, and hidden again"
    wins['j' if s == 'h' else 'h'].minimise(); back.focus(wins[s]); sync(s, 3); shot(name, s); r = ocr.read(wins[s].shot()); wins[s].minimise(); say('LOOK', name, s, r['raw'][-40:]); return r
def text(s, t):
    w = wins[s]
    if back.OS == 'x11': sp.run(['xdotool', 'type', '--delay', '120', t]); return
    for c in t:
        v = back.u.VkKeyScanW(back.ctypes.c_wchar(c)); shift = v >> 8 & 1
        if shift: w.key('shift', 1); time.sleep(.08)
        w.key(c, 1); time.sleep(.08); w.key(c, 0); time.sleep(.08)
        if shift: w.key('shift', 0); time.sleep(.08)
def fill(s, x, y, t):
    "chooses all of a field and types over it"
    click(s, x, y); sync(s); combo(s, 'ctrl', 'a'); text(s, t); sync(s, 3); say('typed', t)
def mouse(s, x, y, b=1): w = wins[s]; w.move(x, y); sync(s); w.button(b, 1); sync(s, 1); w.button(b, 0); sync(s)
def workers(s, m):
    "all idle workers into group 1 and to the minerals"
    wins['j' if s == 'h' else 'h'].minimise(); back.focus(wins[s]); sync(s); combo(s, 'ctrl', 'i'); combo(s, 'ctrl', '1'); mouse(s, *m, b=3)
MINE = dict(h=(474, 211), j=(646, 392))
def shell(env):
    "commands from the file OUT/cmd, for calibration"
    f = OUT / 'cmd'; say('shell')
    while True:
        if f.exists():
            time.sleep(.1); c = f.read_text(); f.unlink()
            try: exec(c, env)
            except Exception as x: say('ERR', repr(x))
            say('#done')
        time.sleep(.2)
def run(secs):
    "both windows minimised, so that the match goes at its own speed"
    for s in 'hj': wins[s].minimise()
    time.sleep(secs * (.4 if a.quick else 1))
def netsh(*c):
    if back.OS == 'win': r = sp.run(['netsh', 'interface', *c], capture_output=True, text=True, errors='replace'); say('netsh', *c, '->', r.returncode, (r.stdout + r.stderr).strip()[:160])
LOOP = 'Loopback Pseudo-Interface 1'
def still(s, secs, what):
    "how long the window takes to answer the system, asked every 20 ms"
    if back.OS != 'win': return time.sleep(min(secs, 6))
    import ctypes as c; f = back.u.SendMessageTimeoutW; r = c.c_size_t(); f.argtypes = [back.wt.HWND, c.c_uint, c.c_size_t, c.c_size_t, c.c_uint, c.c_uint, c.c_void_p]
    out = []; e = time.time() + secs
    while time.time() < e:
        t1 = time.perf_counter(); f(wins[s].h, 0, 0, 0, 0, 20000, c.byref(r)); out.append((time.time(), (time.perf_counter() - t1) * 1000)); time.sleep(.02)
    q = sorted(x for _, x in out); n = len(q); say('ANSWER', what, s, n, 'asked; ms: median %.0f, 90%% %.0f, 99%% %.0f, worst %.0f' % (q[n // 2], q[n * 9 // 10], q[n * 99 // 100], q[-1]))
    with open(OUT / 'answers.csv', 'a') as g: [g.write('%s,%.3f,%.1f\n' % (what, t1, x)) for t1, x in out]
def adapters():
    "what if-addrs asks Windows for (GetAdaptersAddresses), timed from outside the game"
    if back.OS != 'win': return
    import ctypes as c; f = c.windll.iphlpapi.GetAdaptersAddresses; ms = []
    for _ in range(200):
        t1 = time.perf_counter(); n = c.c_ulong(15000); b = c.create_string_buffer(n.value); r = f(0, 0x3E, None, b, c.byref(n))
        if r == 111: b = c.create_string_buffer(n.value); r = f(0, 0x3E, None, b, c.byref(n))
        ms.append((time.perf_counter() - t1) * 1000); time.sleep(.01)
    ms.sort(); say('GetAdaptersAddresses, 200 times, code', r, 'ms: median %.2f, 99%% %.2f, worst %.2f' % (ms[100], ms[198], ms[-1])); sp.run('ipconfig', shell=True, stdout=open(OUT / 'ipconfig.txt', 'wb'))
def enter(s): press(s, 'Return'); sync(s)
def seek_button(): return next((g for g in golds(wins['j'].shot()) if g[2] > 150 and g[1] < 530 and 480 < g[0] < 620), None)
def refill(t, name):
    b = until('the field for ' + t, seek_button, 30)
    if not b: say('NO FIELD for', t); shot('x-no-field', 'j'); return
    fill('j', 640, b[1] - 64, t); shot('typed-' + name, 'j'); enter('j'); W(2.5); shot('entered-' + name, 'j')
def counts(tp): return 'from the host %d datagrams (sent from %s), from the guest %d; bytes of turns %d and %d' % (tp.h.grams, tp.sources, tp.j.grams, tp.h.got, tp.j.got)
def offered(): return next((g for g in golds(wins['j'].shot()) if g[2] > 200 and g[1] < 560 and g[0] < 1000), None)
def hosting():
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); still('h', 4, 'just hosted'); shot('hosting', 'h'); still('h', 40, 'waiting'); adapters()
    netsh('ipv4', 'add', 'address', LOOP, '192.168.77.5', '255.255.255.0'); W(8); shot('address-added', 'h'); netsh('ipv4', 'delete', 'address', LOOP, '192.168.77.5'); W(16); shot('address-gone', 'h')
def joining():
    draw('j'); fill('j', 640, 333, '198.51.100'); enter('j'); W(1.5); shot('join-wrong', 'j'); fill('j', 640, 333, f'127.0.0.1:{a.port + 1}'); enter('j'); W(3); say('Enter joined', not gold_at('j', *GO)); shot('join-entered', 'j')
def loading(t0):
    told = set(); nxt = 0; back.focus(wins['j'], 1)
    while time.time() < t0 + 280 and not {'h', 'j'} <= told:
        until('', lambda: True, 1)
        for s, side in (('h', t1.h), ('j', t1.j)):
            if side.ready and s not in told: told.add(s); say(s, 'has loaded, %.1f s after Accept' % (side.ready - t0))
        if 'seen' not in told and time.time() > t0 + 45 and all(clock(s) is not None for s in ('j', 'h')) and not back.focus(wins['j']) is None: told.add('seen'); seen = time.time(); say('both show the map, %.1f s after Accept; loaded by their datagrams:' % (seen - t0), told)
        if 'seen' in told and time.time() > seen + 60 and not {'h', 'j'} <= told:
            say('STANDS: 60 s after both show the map the match has not begun', counts(t1)); shot('stands'); still('h', 5, 'stands'); still('j', 5, 'stands'); run(15); say('after 15 s minimised', counts(t1)); break
        if time.time() >= nxt: desktop_any('load-%03.0f' % (time.time() - t0)); nxt = time.time() + 3
        time.sleep(.1)
    for s, side in (('h', t1.h), ('j', t1.j)): say(s, 'longest silence %.1f s, from %.1f s after Accept' % longest(side, t0, time.time()))
def desktop_any(n):
    if back.OS == 'win': desktop(n)
    else: wins['j'].shot().save(OUT / f'{n}.png')
def drawn(secs):
    "does the match go on with both windows drawn, and with one?"
    for w in ('hj', 'j', 'h'):
        for s in 'hj': wins[s].minimise()
        for s in w: draw(s)
        n = (t1.h.got, t1.j.got); g = (t1.h.grams, t1.j.grams); time.sleep(secs); say('DRAWN', w, secs, 's: bytes of turns h +%d j +%d; datagrams h +%d j +%d' % (t1.h.got - n[0], t1.j.got - n[1], t1.h.grams - g[0], t1.j.grams - g[1]))
        if w != 'hj': still(w, 5, 'drawn alone')
        shot('drawn-' + w, w)
def nothing(s):
    "a click on empty ground: nothing is chosen any more"
    back.focus(wins[s]); mouse(s, 1050, 470) if s == 'j' else mouse(s, 640, 480)
def pace(what, secs):
    "how fast the match goes while both windows are hidden"
    for s in 'hj': wins[s].minimise()
    time.sleep(25); tp = t3 or t1; n = (tp.h.grams, tp.j.grams); time.sleep(secs); say('PACE', what, 'hidden for 25 s, then in', secs, 's: datagrams per second h %.1f j %.1f' % ((tp.h.grams - n[0]) / secs, (tp.j.grams - n[1]) / secs))
def long():
    "start, orders, the pace with and without chosen units, nothing chosen from then on"
    global t2
    t2 = t1; step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(2); step('j', *GO, lambda: not gold_at('j', *GO), 'Join'); W(2); t0 = accept(); time.sleep(75)
    until('both worlds', lambda: all(clock(s) is not None for s in 'hj'), 200); say('both show the map, %.1f s after Accept' % (time.time() - t0)); pace('nothing chosen', 30)
    for s in 'hj': workers(s, MINE[s])
    pace('workers chosen on both sides', 60); [look(s, 'chosen') for s in 'jh']
    for s in 'jh': draw(s); sync(s); nothing(s); shot('nothing-chosen', s); wins[s].minimise()
    pace('nothing chosen again', 60); [look(s, 'not-chosen') for s in 'jh']
def moved():
    global t2
    for s in 'hj': look(s, 'before-cut')
    draw('j'); t2 = tap.Tap(('127.0.0.2', a.port + 1), ('127.0.0.1', a.port), OUT / 'ticks2.csv'); t1.cut = True; c = time.time(); say('CUT', counts(t1))
    while time.time() < c + 150 and not seek_button(): time.sleep(.3)
    say('THE FIELD after %.1f s' % (time.time() - c)); shot('field', 'j'); look('h', 'host-when-cut'); draw('j'); sync('j')
    refill('198.51.100', 'no-address'); refill('127.0.0.9:7299', 'wrong'); time.sleep(8); shot('wrong-later', 'j')
    say('nobody there yet:', counts(t2)); refill('127.0.0.2', 'right'); until('datagrams on the new way', lambda: t2.h.grams and t2.j.grams, 30); say('new way:', counts(t2))
    shot('found', 'j'); look('h', 'found'); run(45)
    for n in range(2): [look(s, f'goes-on-{n}') for s in 'hj']; run(45)
    say('new way:', counts(t2), '; old way:', counts(t1))
def comeback():
    global t3
    run(a.idle); look('j', 'before-kill'); t3 = tap.Tap(('::1', a.port + 2), ('::1', a.port), OUT / 'ticks3.csv')
    procs['j'].kill(); procs['j'].wait(); t2.cut = True; say('KILLED j'); draw('h'); W(12); shot('partner-gone', 'h'); W(25); look('h', 'partner-gone-later'); del procs['j']; client('j')
    g = until('the offer', offered, 90); W(2); shot('offer', 'j')
    if not g: return say('NO OFFER')
    if a.weak and back.OS == 'win': import psutil; psutil.Process(procs['j'].pid).cpu_affinity([0]); say('Ben has one core')
    fill('j', 640, g[1] - 64, f'[::1]:{a.port + 2}'); shot('offer-typed', 'j'); enter('j'); k = time.time(); n = 0
    while time.time() < k + 600:
        shot('back-%03.0f' % (time.time() - k), 'j')
        if n % 3 == 2: back.focus(wins['h']); sync('h'); shot('back-%03.0f' % (time.time() - k), 'h'); wins['h'].minimise()
        n += 1
        if 'Orders take' in log('j'): say('PLAYS AGAIN %.0f s after Enter' % (time.time() - k)); break
        if offered() and time.time() > k + 25: say('OFFERED AGAIN'); shot('x-offered-again', 'j'); break
        time.sleep(3)
    if a.weak and back.OS == 'win': psutil.Process(procs['j'].pid).cpu_affinity(list(range(os.cpu_count())))
    pace('after the comeback', 25); [look(s, 'after-back') for s in 'hj']; say('third way:', counts(t3))
def ending():
    "Ben builds one supply building, his workers destroy his hall, then that building"
    red = lambda x0, y0, x1, y1: (lambda q: ((q[..., 0] > 150) & (q[..., 1] < 100)).mean())(np.asarray(wins['j'].shot().convert('RGB')).astype(int)[y0:y1, x0:x1])
    for n in range(6):
        z = look('j', f'minerals-{n}')
        if z['ok'] and z['m'] >= 100: break
        run(40)
    draw('j'); sync('j'); [(press('j', k), sync('j')) for k in '1ur']; mouse('j', *SITE); shot('placed', 'j'); nothing('j'); run(60); draw('j'); sync('j', 3); shot('built', 'j')
    wins['j'].move(640, 640); [(press('j', k), sync('j')) for k in '1q']; mouse('j', *HALL); shot('attacks-own-hall', 'j'); nothing('j')
    for n in range(8):
        run(45); draw('j'); sync('j', 3); q = red(570, 250, 700, 330); say('hall red %.3f' % q, 'clock', clock('j')); shot(f'hall-{n}', 'j')
        if q < .03: break
    for n in range(4): run(25); look('h', f'revealed-{n}')
    draw('h'); sync('h', 3); shot('before-space', 'h'); press('h', 'space'); sync('h', 3); shot('space', 'h'); look('j', 'revealed'); draw('j'); sync('j')
    [(press('j', k), sync('j')) for k in '1q']; mouse('j', *DEPOT); shot('attacks-last', 'j'); nothing('j')
    for n in range(6):
        run(35); draw('j'); sync('j', 3); q = red(DEPOT[0] - 40, DEPOT[1] - 35, DEPOT[0] + 40, DEPOT[1] + 35); say('last building red %.3f' % q); shot(f'last-{n}', 'j')
        if q < .03: break
    for s in 'jh': look(s, 'end')
    to_setup(); W(3); shot('setup-again'); leave()
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC)
threading.Thread(target=sample, daemon=True).start()
HALL, SITE, DEPOT = (634, 260), (300, 420), (312, 408)
netsh('ipv4', 'add', 'address', LOOP, '127.0.0.2', '255.0.0.0')
t1 = tap.Tap(('127.0.0.1', a.port + 1), ('127.0.0.2', a.port), OUT / 'ticks.csv'); t = t1; t3 = None; loads()
def play4():
    hosting(); joining(); t0 = accept(); loading(t0)
    for s in 'hj': say('clock', s, until('bar ' + s, lambda: clock(s) is not None, 200) and clock(s), '%.1f s after Accept' % (time.time() - t0))
    W(3); shot('opening'); run(15); drawn(20)
    for s in 'hj': draw(s); workers(s, MINE[s]); shot('mining', s); wins[s].minimise()
    run(30); moved()
def short():
    "the same without the questions about hosting, joining and loading; Ben joins by Enter"
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(2); fill('j', 640, 333, f'127.0.0.1:{a.port + 1}'); enter('j'); W(2); t0 = accept(); time.sleep(75)
    until('both worlds', lambda: all('map' and clock(s) is not None for s in 'hj'), 200); say('both show the map, %.1f s after Accept' % (time.time() - t0), counts(t1)); run(60); say('after a minute hidden', counts(t1))
    n = t1.h.grams; time.sleep(30); say('30 s more hidden:', t1.h.grams - n, 'datagrams of the host')
    for s in 'hj': workers(s, MINE[s]); shot('mining', s)
    run(60); moved()
import traceback
for name, f in (('play', play4), ('short', short), ('long', long), ('back', comeback), ('end', ending)):
    if name in SC:
        try: f()
        except Exception: say('ERROR in', name, traceback.format_exc()); shot('x-error')
if 'shell' in SC: shell(globals())
notes(); say('changes of the window', {s: log(s).count('The window is') for s in 'hj'}); finish(0)
