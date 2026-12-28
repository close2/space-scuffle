"""Two copies of the packaged game on one computer, host "Ada" and guest "Ben", on Twin Terraces: minimised windows, IPv6, a crash and the way back.

retest.py PACKAGE OUT [--scenes f2,ipv6,crash,late] [--slow FACTOR] [--quick] [-- client arguments]
"""
import argparse, os, re, shutil, subprocess as sp, sys, threading, time
from pathlib import Path
import back, ocr, tap
import numpy as np
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path)
p.add_argument('--scenes', default='f2,ipv6,crash,late'); p.add_argument('--slow', type=float, default=1); p.add_argument('--quick', action='store_true')
p.add_argument('--rounds', type=int, default=4); p.add_argument('--port', type=int, default=7250); p.add_argument('--map', default='twin_terraces'); p.add_argument('client', nargs='*'); a = p.parse_args(); SC = a.scenes.split(',')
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
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC)
threading.Thread(target=sample, daemon=True).start()
if 'first' in SC:
    t = tap.Tap(('127.0.0.1', a.port + 1), ('127.0.0.1', a.port), OUT / 'ticks.csv'); shaders()
    for n in range(1, a.rounds + 1):
        if not first_match(n, 'jhjh'[(n - 1) % 4]): continue
        if n == 2: surrender(); results()
        if n == 3: crash(); surrender(); results()
    notes(); hidden_times(); t.raw.flush(); finish(0)
first = f'127.0.0.1:{a.port + 1}' if 'f2' in SC else '192.168.1.20:7250'
client('h'); client('j', first); desktop('d-start'); shot('setup')
if wins['h'].size()[0] < 1280: say('the window does not fit this screen'); finish(2)
if set(SC) & {'f2', 'late'}: t = tap.Tap(('127.0.0.1', a.port + 1), ('127.0.0.1', a.port), OUT / 'ticks.csv')
if 'f2' in SC:
    play(); W(3)
    phase('both drawn, right after loading', 40, t); shot('start')
    rest('h'); rest('j'); phase('BOTH MINIMISED', 180, t); hidden_times()
    draw('h'); phase('HOST DRAWN, GUEST MINIMISED', 90, t); say('clock h', clock('h'))
    rest('h'); draw('j'); phase('GUEST DRAWN, HOST MINIMISED', 90, t); say('clock j', clock('j'))
    rest('j'); phase('BOTH MINIMISED AGAIN', 120, t)
    draw('j'); say('clock j', clock('j')); hidden_times()
    surrender(); results(); to_setup(); shot('setup-again')
if set(SC) & {'ipv6', 'crash'}:
    draw('j'); type_address('j', f'[::1]:{a.port}'); shot('typed', 'j'); play(f'[::1]:{a.port}'); t1 = time.time(); mine('h'); shot('ipv6-start')
    c0 = clock('j'); rest('h'); rest('j'); time.sleep(25 if a.quick else 80); draw('j'); c1 = clock('j'); shot('ipv6-minute'); say('IPV6 clock from', c0, 'to', c1, 'in', round(time.time() - t1), 's')
if 'crash' in SC:
    rest('h'); draw('j'); shot('before-crash', 'j'); procs['j'].kill(); procs['j'].wait(); say('KILLED j'); draw('h')
    time.sleep(12); shot('partner-gone', 'h'); rest('h'); del procs['j']; client('j')
    until('the offer', lambda: any(250 < g[1] < 530 and g[2] > 150 for g in golds(wins['j'].shot())), 60); W(2); shot('offer', 'j')
    g = golds(wins['j'].shot()); say('golden in the offer', g); g = [x for x in g if 250 < x[1] < 530]
    if g:
        x = g[0]; t1 = time.time(); step('j', x[0], x[1], lambda: not gold_at('j', x[0], x[1]), 'Back into the match'); shot('coming-back', 'j'); shot('partner-coming', 'h'); rest('h'); rest('j')
        until('the guest plays again', lambda: 'Orders take' in log('j'), 240); say('back after', round(time.time() - t1), 's'); shot('back', 'j')
        c0 = until('a clock', lambda: clock('j'), 60); rest('h'); rest('j'); time.sleep(20 if a.quick else 50); draw('j'); say('AFTER THE CRASH clock j from', c0, 'to', clock('j')); shot('back-later'); surrender(); results()
if 'late' in SC:
    # the host's answers take a second, so that the guest's surrender is under way for some pictures before it counts
    for s in 'hj': wins.pop(s); procs.pop(s).kill()
    W(3); client('h', extra=['--net-delay-ms', '1000']); client('j', f'127.0.0.1:{a.port + 1}')
    t.j.__init__(); t.h.__init__(); play(); shot('late-start'); rest('h'); rest('j'); time.sleep(20); surrender(kill=t); procs['j'].wait(); del procs['j']; draw('h'); until('the result of the host', lambda: any(250 < g[1] < 530 for g in golds(wins['h'].shot())), 60); W(1); shot('host-result', 'h')
    client('j'); until('the offer', lambda: any(250 < g[1] < 530 and g[2] > 150 for g in golds(wins['j'].shot())), 60); W(2); shot('late-offer', 'j')
    g = [x for x in golds(wins['j'].shot()) if 250 < x[1] < 530]
    if g: step('j', g[0][0], g[0][1], lambda: not gold_at('j', g[0][0], g[0][1]), 'Back into the ended match'); W(12); shot('late-answer', 'j')
hidden_times(); say('records', {s: [f.name for f in (OUT / f'rec-{s}').glob('*')] for s in 'hj'})
finish(0)
