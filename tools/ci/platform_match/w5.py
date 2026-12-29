"""windows-5: the pace of slow windows, names of computers, a pause over a comeback, camera places, a match to the end. w5.py PACKAGE OUT --scenes a,b"""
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
def clock(s):
    back.focus(wins[s]); W(.3); z = ocr.read(wins[s].shot()); return z['t'] if z['ok'] else None
def fresh(s): return log(s)[mark[s]:]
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
    shot('question', 'h'); step('h', g[0][0], g[0][1], lambda: 'Orders take' in fresh('h') or not gold_at('h', g[0][0], g[0][1]), 'Accept'); return time.time()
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
def still(s, secs, what):
    "how long the window takes to answer the system, asked every 20 ms"
    if back.OS != 'win': return time.sleep(min(secs, 6))
    import ctypes as c; f = back.u.SendMessageTimeoutW; r = c.c_size_t(); f.argtypes = [back.wt.HWND, c.c_uint, c.c_size_t, c.c_size_t, c.c_uint, c.c_uint, c.c_void_p]
    out = []; e = time.time() + secs
    while time.time() < e:
        t1 = time.perf_counter(); f(wins[s].h, 0, 0, 0, 0, 20000, c.byref(r)); out.append((time.time(), (time.perf_counter() - t1) * 1000)); time.sleep(.02)
    q = sorted(x for _, x in out); n = len(q); say('ANSWER', what, s, n, 'asked; ms: median %.0f, 90%% %.0f, 99%% %.0f, worst %.0f' % (q[n // 2], q[n * 9 // 10], q[n * 99 // 100], q[-1]))
    with open(OUT / 'answers.csv', 'a') as g: [g.write('%s,%.3f,%.1f\n' % (what, t1, x)) for t1, x in out]
def enter(s): press(s, 'Return'); sync(s)
def counts(tp): return 'from the host %d datagrams (sent from %s), from the guest %d; bytes of turns %d and %d' % (tp.h.grams, tp.sources, tp.j.grams, tp.h.got, tp.j.got)
def offered(): return next((g for g in golds(wins['j'].shot()) if g[2] > 200 and g[1] < 560 and g[0] < 1000), None)
def desktop_any(n):
    if back.OS == 'win': desktop(n)
    else: wins['j'].shot().save(OUT / f'{n}.png')
def nothing(s):
    "a click on empty ground: nothing is chosen any more"
    back.focus(wins[s]); mouse(s, 1050, 470) if s == 'j' else mouse(s, 640, 480)
def ending():
    "Ben builds one supply building, his workers destroy his hall, then that building"
    red = lambda x0, y0, x1, y1: (lambda q: ((q[..., 0] > 150) & (q[..., 1] < 100)).mean())(np.asarray(wins['j'].shot().convert('RGB')).astype(int)[y0:y1, x0:x1])
    draw('j'); sync('j'); wins['j'].move(640, 640)
    if 'pause' in SC: press('j', 'F1'); sync('j', 4)
    for n in range(6):
        z = look('j', f'minerals-{n}')
        if z['ok'] and z['m'] >= 100: break
        run(40)
    draw('j'); sync('j'); [(press('j', k), sync('j')) for k in '1ur']; mouse('j', *SITE); shot('placed', 'j'); nothing('j'); run(60); draw('j'); sync('j', 3); shot('built', 'j')
    wins['j'].move(640, 640); [(press('j', k), sync('j')) for k in '1q']; mouse('j', *HALL); shot('attacks-own-hall', 'j'); nothing('j')
    for n in range(8):
        run(30); draw('j'); sync('j', 3); q = red(570, 250, 700, 330); say('hall red %.3f' % q, 'clock', clock('j')); shot(f'hall-{n}', 'j')
        if q < .08: break
    run(18); [(look('h', f'revealed-{n}'), run(13)) for n in range(4)]
    draw('h'); sync('h', 3); shot('before-space', 'h'); press('h', 'space'); sync('h', 3); shot('space', 'h'); look('j', 'revealed'); draw('j'); sync('j')
    [(press('j', k), sync('j')) for k in '1q']; mouse('j', *DEPOT); shot('attacks-last', 'j'); nothing('j')
    for n in range(6):
        run(30); draw('j'); sync('j', 3); q = red(DEPOT[0] - 40, DEPOT[1] - 35, DEPOT[0] + 40, DEPOT[1] + 35); say('last building red %.3f' % q); shot(f'last-{n}', 'j')
        if any(250 < g[1] < 560 and g[2] > 150 for g in golds(wins['j'].shot())): say('a result stands'); break
    else: say('NO END BY DESTRUCTION: Ben gives up'); [mark.update({s: len(log(s))}) for s in 'hj']; surrender(); W(8)
    for s in 'jh': look(s, 'end')
    to_setup(); W(3); shot('setup-again')
def ticks(tp, side):
    "ticks this side has sent its turns for, by the bytes of its stream: one for an empty turn, nine more for each checksum"
    return getattr(tp, side).got
def both(): return ' '.join(f'{s} {clock(s)}' for s in 'hj')
def rate(what, secs, show):
    "how fast the match goes with only the windows of `show` on the screen"
    if a.quick: secs = 10
    for s in 'hj': wins[s].minimise() if s not in show else draw(s)
    time.sleep(6); n = (time.time(), t1.h.got, t1.j.got, t1.h.grams, t1.j.grams); m = [n]
    c0 = (clock(show[0]), time.time()) if show else None
    while time.time() < n[0] + secs: time.sleep(10); m.append((time.time(), t1.h.got, t1.j.got, t1.h.grams, t1.j.grams))
    d = m[-1][0] - n[0]; say('RATE', what, '| on the screen:', show or 'none', '| %.0f s | ticks a second by the stream h %.1f j %.1f | datagrams a second h %.1f j %.1f | each 10 s:' % (d, *[(m[-1][k] - n[k]) / d / PER for k in (1, 2)], *[(m[-1][k] - n[k]) / d for k in (3, 4)]), ' '.join('%.1f' % ((y[1] - x[1]) / (y[0] - x[0]) / PER) for x, y in zip(m, m[1:])))
    if show: c1 = (clock(show[0]), time.time()); say('  clock', show[0], c0[0], '->', c1[0], 'in %.0f s' % (c1[1] - c0[1])); desktop('rate-' + what.replace(' ', '-'))
PER = 1.0
def match_relay():
    "match 1, through the relay: after Accept nothing is touched, both windows stay open"
    global PER
    draw('h'); W(1)
    if gold_at('h', *GO): step('h', *GO, lambda: not gold_at('h', *GO), 'Host')
    W(2); draw('j'); fill('j', 640, 333, f'127.0.0.1:{a.port + 1}'); enter('j'); W(2); t0 = accept(); told = set()
    while time.time() < t0 + 300 and len(told) < 3:
        until('', lambda: True, 1); time.sleep(.2)
        for s, side in (('h', t1.h), ('j', t1.j)):
            if side.ready and s not in told: told.add(s); say(s, 'has loaded, %.1f s after Accept' % (side.ready - t0))
        if t1.h.turns > 25 and t1.j.turns > 25: told.add('runs'); say('THE MATCH RUNS BY ITSELF, 25 ticks sent by both %.1f s after Accept' % (time.time() - t0), counts(t1))
    if 'runs' not in told: say('THE MATCH DOES NOT START in 300 s', counts(t1)); desktop('d-stands'); return
    desktop('starts'); m = [(time.time(), t1.h.turns, t1.j.turns)]
    for _ in range(1 if a.quick else 9): time.sleep(10); m.append((time.time(), t1.h.turns, t1.j.turns))
    say('UNTOUCHED, both open, %.0f s: ticks a second h %.1f j %.1f; each 10 s:' % (m[-1][0] - m[0][0], *[(m[-1][k] - m[0][k]) / (m[-1][0] - m[0][0]) for k in (1, 2)]), ' '.join('%.1f' % ((y[1] - x[1]) / (y[0] - x[0])) for x, y in zip(m, m[1:])), counts(t1)); desktop('untouched')
    PER = 10.0; say('bytes of the stream for a tick: %.3f, 10 with the checksum of each' % (t1.h.got / max(1, t1.h.turns)), 'empty turns', t1.h.turns, 'checksums', t1.h.sums, 'unread', t1.h.other)
    say('clocks', both()); shot('opening'); rate('both open, nothing chosen', 40, 'hj'); rate('nothing chosen', 40, '')
    for s in 'hj': workers(s, MINE[s]); shot('mining', s)
    for w in ('hj', 'h', 'j', ''): rate('workers chosen ' + (w or 'hidden'), 60, w)
    draw('h'); say('longest silences h %.1f s from %.1f s after Accept, j' % longest(t1.h, t0, time.time()), '%.1f s from %.1f s' % longest(t1.j, t0, time.time()))
def places(name):
    "the four camera places of Ben, called back one after the other"
    draw('j'); sync('j'); out = []
    for k in range(1, 5): wins['j'].move(640, 640); press('j', f'F{k}'); sync('j', 4); W(3); shot(f'{name}-F{k}', 'j'); out.append(np.asarray(wins['j'].shot().convert('L').crop((3, 545, 177, 716))).astype(int))
    return out
def outlines(im): return im > 225
def press_pause(s, what):
    "the button at the top right, which changes its word; pressed once"
    f = lambda: np.asarray(wins[s].shot().convert('L').crop((1142, 4, 1200, 20))).astype(int)
    draw(s); sync(s); x = f(); click(s, 1170, 12); wins[s].move(900, 400); r = until(what, lambda: np.abs(f() - x).mean() > 4, 25); say('PRESSED', what, s, 'word changed' if r else 'NO CHANGE'); shot(what.replace(' ', '-'), s)
def watch(s, test, secs):
    "looks at one window, the other one untouched behind it, and keeps each picture whose sign or notices changed"
    back.focus(wins[s]); wins[s].move(900, 450); e = time.time() + secs; last = None; done = False
    while time.time() < e and not done:
        done = test(); im = wins[s].shot(); x = np.asarray(im.convert('L').crop((390, 30, 890, 300))).astype(int)
        if last is None or (np.abs(x - last) > 60).mean() > .002: last = x; nshot[0] += 1; n = f'{nshot[0]:02}-watch-{s}'; im.save(OUT / f'{n}.png'); say('watch', n)
        time.sleep(.3)
def back_again(tp=None, host=True):
    "Ben's program new; he presses Back; pictures of both until he plays"
    client('j'); g = until('the offer', offered, 90); W(2); shot('offer', 'j')
    if not g: return say('NO OFFER')
    step('j', g[0], g[1], lambda: not offered(), 'Back into the match'); k = time.time(); n = 0
    while time.time() < k + 420:
        if n >= 1: rest('j'); watch('h', lambda: 'Orders take' in log('j'), 200); say('PLAYS AGAIN %.0f s after Back' % (time.time() - k)); watch('h', lambda: False, 25); break
        w = 'h' if n % 3 == 2 else 'j'; n += 1; back.focus(wins[w]); sync(w, 1); shot('back-%03.0f' % (time.time() - k), w)
        if 'Orders take' in log('j'): say('PLAYS AGAIN %.0f s after Back' % (time.time() - k)); break
        if offered() and time.time() > k + 25: say('OFFERED AGAIN'); shot('x-offered-again', 'j'); return
        time.sleep(2)
def pause_scene():
    "Ben keeps four places and is killed; Ada pauses; he comes back; the pause must stand with its 3:00"
    draw('j'); wins['h'].minimise(); sync('j')
    for k, at in enumerate((None, (30, 580), (110, 560), (150, 680)), 1):
        if at: mouse('j', *at)
        wins['j'].move(640, 640); sync('j'); combo('j', 'ctrl', f'F{k}')
    before = places('place-before'); d = [[round(float((outlines(x) != outlines(y)).mean()) * 1000, 1) for y in before] for x in before]; say('places differ among each other (per mille of the minimap):', d)
    mouse('j', 90, 630); sync('j'); shot('last-view', 'j'); shot('before-kill', 'h'); q = procs.pop('j'); q.kill(); q.wait(); say('KILLED j'); draw('h')
    W(4); press_pause('h', 'pause while away'); W(12); shot('pause-later', 'h'); back_again(); c = clock('h'); say('clock h', c)
    shot('paused-both'); time.sleep(20); shot('paused-20s-later'); say('clocks 20 s later', both()); after = places('place-after')
    say('F1 to F4 before against after (per mille of the minimap):', [round(float((outlines(x) != outlines(y)).mean()) * 1000, 1) for x, y in zip(before, after)]); shot('still-paused'); say('clocks', both())
    press_pause('h', 'resume'); time.sleep(15); shot('goes-on'); say('clocks', both()); time.sleep(15); say('clocks 15 s later', both())
NAMES_PS = r"""
$n = $env:COMPUTERNAME; "COMPUTERNAME $n, hostname $(hostname)"
Get-NetIPInterface | Sort-Object InterfaceMetric | Format-Table InterfaceAlias,AddressFamily,InterfaceMetric,ConnectionState -AutoSize
Get-NetIPAddress | Format-Table InterfaceAlias,IPAddress,PrefixLength,AddressState,SkipAsSource -AutoSize
Get-NetConnectionProfile | Format-Table Name,InterfaceAlias,NetworkCategory
foreach ($q in $n, "$n.local", $n.ToLower(), "no-such-pc", "no-such-pc.local", "nosuch.example") {
  "--- Resolve-DnsName $q"; $t = [Diagnostics.Stopwatch]::StartNew()
  try { Resolve-DnsName $q -ErrorAction Stop | Format-Table Name,Type,Section,IPAddress -AutoSize | Out-String -Width 160 } catch { "  $($_.Exception.Message)" }
  "  $($t.ElapsedMilliseconds) ms"
}
"--- LLMNR and NetBIOS only"; try { Resolve-DnsName $n -LlmnrNetbiosOnly -ErrorAction Stop | Format-Table Name,Type,IPAddress -AutoSize | Out-String -Width 160 } catch { "  $($_.Exception.Message)" }
"""
def resolve(n):
    "the call Rust's to_socket_addrs makes: getaddrinfo for a stream"
    import socket; q = time.time()
    try: r = [x[4][0] for x in socket.getaddrinfo(n, 7250, type=socket.SOCK_STREAM)]
    except OSError as x: r = repr(x)
    say('getaddrinfo', n, '%.2f s' % (time.time() - q), r); return r
def asked_by_others(name):
    "what this computer answers to somebody in each of its networks: mDNS and LLMNR questions sent out over that card"
    import socket, struct
    own = [x for x in socket.gethostbyname_ex(socket.gethostname())[2]]
    for card in own:
        for kind, group, port, full in (('mDNS', '224.0.0.251', 5353, name + '.local'), ('LLMNR', '224.0.0.252', 5355, name)):
            for t, tn in ((1, 'A'), (28, 'AAAA')):
                q = struct.pack('>6H', 77, 0, 1, 0, 0, 0) + b''.join(bytes([len(p)]) + p.encode() for p in full.split('.')) + b'\0' + struct.pack('>2H', t, 0x8001 if kind == 'mDNS' else 1)
                k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.bind((card, 0)); k.settimeout(2); k.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(card)); k.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_LOOP, 1); got = []
                try:
                    k.sendto(q, (group, port))
                    while True:
                        d, who = k.recvfrom(4096); i = 12
                        for _ in range(struct.unpack('>H', d[4:6])[0]):
                            while d[i]: i += d[i] + 1
                            i += 5
                        for _ in range(sum(struct.unpack('>3H', d[6:12]))):
                            while d[i] and d[i] < 192: i += d[i] + 1
                            i += 2 if d[i] >= 192 else 1; ty, _c, _ttl, n = struct.unpack('>HHIH', d[i:i + 10]); i += 10
                            if ty == 1: got.append(socket.inet_ntoa(d[i:i + 4]))
                            if ty == 28: got.append(socket.inet_ntop(socket.AF_INET6, d[i:i + 16]))
                            i += n
                        got.append('from ' + who[0])
                except socket.timeout: pass
                except Exception as x: got.append(repr(x))
                k.close(); say('ASKED over the card', card, kind, tn, full, '->', got or 'no answer')
def join_name(text_, tag, to=25):
    "types it, Enter; how long until the host is asked, or the words of the fault; the host declines"
    draw('j'); fill('j', 640, 333, text_); shot('name-typed-' + tag, 'j'); q = time.time(); press('j', 'Return'); W(.7); wins['j'].shot().save(OUT / f'name-{tag}-early.png')
    r = None
    while time.time() < q + to and not r:
        time.sleep(.15)
        if gold_at('j', *GO) and time.time() > q + 1.5: r = 'back at the setup'
        elif t_asked(): r = 'the host is asked'
    say('NAME', text_, '->', r or 'NOTHING', '%.1f s after Enter' % (time.time() - q)); shot('name-' + tag, 'j')
    if r != 'the host is asked':
        until('the setup of j again', lambda: gold_at('j', *GO), 40); shot(f'name-{tag}-end', 'j'); return False
    WORKS.append(text_); return True
WORKS = []
def t_asked(): return [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and x[0] < 640 + 300 and not gold_at('h', *GO)] if back.focus(wins['h']) is not None else None
def decline():
    g = until('the question', t_asked, 20)
    if g: shot('question', 'h'); step('h', g[0][0] - 176, g[0][1], lambda: not t_asked(), 'Decline')
    until('the setup of j', lambda: back.focus(wins['j']) is not None and gold_at('j', *GO), 30); shot('declined', 'j')
def hosts(line):
    f = Path(os.environ['SystemRoot']) / 'System32/drivers/etc/hosts'
    with open(f, 'a') as o: o.write('\n' + line + '\n')
def computer():
    import socket; return os.environ.get('COMPUTERNAME') or socket.gethostname()
def names():
    n = computer(); others = [n, n + '.local', n.lower(), n.lower() + '.local', n.upper(), 'no-such-pc', 'no-such-pc.local', 'nosuch.example']
    if back.OS == 'win':
        (OUT / 'names.ps1').write_text(NAMES_PS); r = sp.run(['pwsh', '-NoProfile', '-File', str(OUT / 'names.ps1')], capture_output=True, text=True, errors='replace', timeout=180); (OUT / 'names.txt').write_text(r.stdout + r.stderr, encoding='utf-8'); print(r.stdout[-7000:], r.stderr[-1500:], flush=True)
        hosts('192.0.2.99 two.example\n127.0.0.2 two.example\n127.0.0.2 owt.example\n192.0.2.99 owt.example'); others += ['two.example', 'owt.example']
    for x in others: resolve(x)
    if back.OS == 'win': asked_by_others(n)
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(2); shot('hosting', 'h')
    for x, tag in ((n, 'own'), (n + '.local', 'own-local'), (n.upper(), 'upper'), (n.lower() + '.LOCAL', 'lower-LOCAL')):
        if join_name(x, tag): decline()
    for x, tag in (('no-such-pc', 'nosuch'), ('no-such-pc.local', 'nosuch-local'), ('nosuch.example', 'nosuch-dns')) + ((('two.example', 'two'), ('owt.example', 'owt')) if back.OS == 'win' else ()):
        if join_name(x, tag, 40): decline()
CARD_PS = r'''
$PSStyle.OutputRendering = 'PlainText'; $n = $env:COMPUTERNAME
"vSwitch: $((Get-Command New-VMSwitch -ErrorAction SilentlyContinue).Name), docker: $((Get-Service docker -ErrorAction SilentlyContinue).Status)"
try { New-VMSwitch -Name friends -SwitchType Internal -ErrorAction Stop | Out-String } catch { "  New-VMSwitch: $($_.Exception.Message)" }
if (-not (Get-NetAdapter -Name 'vEthernet*' -ErrorAction SilentlyContinue)) { try { Start-Service docker -ErrorAction Stop; Start-Sleep 15 } catch { "  docker: $($_.Exception.Message)" } }
try { New-NetIPAddress -InterfaceAlias 'vEthernet (friends)' -IPAddress 192.168.77.1 -PrefixLength 24 -ErrorAction Stop | Out-Null } catch { "  address: $($_.Exception.Message)" }
Start-Sleep 12
Get-NetIPInterface | Sort-Object InterfaceMetric | Format-Table InterfaceAlias,AddressFamily,InterfaceMetric,ConnectionState -AutoSize | Out-String -Width 160
Get-NetIPAddress | Format-Table InterfaceAlias,IPAddress,PrefixLength,AddressState,SkipAsSource -AutoSize | Out-String -Width 160
foreach ($q in $n, "$n.local") { "--- Resolve-DnsName $q"; try { Resolve-DnsName $q -ErrorAction Stop | Format-Table Name,Type,IPAddress -AutoSize | Out-String -Width 160 } catch { "  $($_.Exception.Message)" } }
'''
def card():
    "a virtual network card like that of Hyper-V, and what the computer's name stands for then"
    n = computer(); say('before'); [resolve(x) for x in (n, n + '.local')]
    if back.OS == 'win':
        (OUT / 'card.ps1').write_text(CARD_PS); r = sp.run(['pwsh', '-NoProfile', '-File', str(OUT / 'card.ps1')], capture_output=True, text=True, errors='replace', timeout=240); (OUT / 'card.txt').write_text(r.stdout + r.stderr, encoding='utf-8'); print(r.stdout[-6000:], r.stderr[-1500:], flush=True)
    say('after'); [resolve(x) for x in (n, n + '.local')]
    if back.OS == 'win': asked_by_others(n)
    draw('h'); W(1); step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(3); shot('hosting', 'h')
    for x, tag in ((n, 'card-own'), (n + '.local', 'card-local')):
        if join_name(x, tag): decline()
def match_name(suffix=os.environ.get('SUFFIX', '.local'), kill=True):
    "a match joined by the computer's name, without a relay; Ben killed and back by the name; then he gives up"
    draw('h'); W(1)
    if gold_at('h', *GO): step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(2)
    draw('j'); name = computer() + suffix; name = name if name in WORKS or 'names' not in SC else (WORKS + ['127.0.0.1'])[0]; say('joins by', name); fill('j', 640, 333, name); enter('j'); W(2); mark.update({s: len(log(s)) for s in 'hj'}); n = {s: log(s).count('Orders take') for s in 'hj'}; t0 = accept()
    if not until('both worlds', lambda: all(log(s).count('Orders take') > n[s] and clock(s) is not None for s in 'hj'), 280): desktop('d-stuck'); return shot('x-no-world')
    say('both show the map %.1f s after Accept' % (time.time() - t0)); c = [(both(), time.time())]; time.sleep(45); say('BY NAME, both open:', c[0][0], '->', both(), 'in %.0f s' % (time.time() - c[0][1]))
    for s in 'hj': workers(s, MINE[s])
    run(60); shot('by-name')
    if kill: q = procs.pop('j'); q.kill(); q.wait(); say('KILLED j'); draw('h'); W(4); press_pause('h', 'pause while away'); back_again(); shot('by-name-back'); press_pause('h', 'resume'); run(30); say('clocks', both())
    for s in 'hj': mark[s] = len(log(s))
    surrender(); W(8); [look(s, 'result') for s in 'jh']; to_setup(); W(3); shot('setup-again')
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC)
threading.Thread(target=sample, daemon=True).start()
HALL, SITE, DEPOT = (634, 260), (300, 420), (312, 408)
t1 = tap.Tap(('127.0.0.1', a.port + 1), ('127.0.0.1', a.port), OUT / 'ticks.csv'); t = t1; t2 = t3 = None; loads()
import traceback
for name, f in (('names', names), ('card', card), ('one', match_relay), ('pause', pause_scene), ('end', ending), ('byname', match_name), ('byname2', lambda: match_name('', False))):
    if name in SC:
        say('SCENE', name)
        try: f()
        except Exception: say('ERROR in', name, traceback.format_exc()); shot('x-error')
if 'shell' in SC: shell(globals())
leave(); notes(); say('changes of the window', {s: log(s).count('The window is') for s in 'hj'}); finish(0)
