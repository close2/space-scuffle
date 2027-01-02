"""mac-2 (from mac-1): matches of two copies of the package on GitHub's Mac. m1.py PACKAGE OUT --scenes a,b"""
import argparse, os, re, signal, shutil, subprocess as sp, sys, threading, time
from pathlib import Path
import back, ocr
import numpy as np
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path)
p.add_argument('--scenes', default='f2,ipv6,crash,late'); p.add_argument('--slow', type=float, default=1); p.add_argument('--quick', action='store_true')
p.add_argument('--rounds', type=int, default=4); p.add_argument('--idle', type=float, default=60); p.add_argument('--weak', action='store_true'); p.add_argument('--minutes', type=float, default=7); p.add_argument('--wall', type=float, default=1300); p.add_argument('--port', type=int, default=7250); p.add_argument('--map', default='twin_terraces'); p.add_argument('client', nargs='*'); a = p.parse_args(); SC = a.scenes.split(',')
OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time()
NAMES = dict(h='Ada', j='Ben'); GO = (1068, 601); SPOT = (620, 280); procs, wins, runs, mark, ENV = {}, {}, dict(h=0, j=0), dict(h=0, j=0), dict(h={}, j={})
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()) + '.%03d' % (time.time() % 1 * 1000), '%7.1f' % (time.time() - T0), *x, flush=True)
def W(s): time.sleep(s * a.slow)
def log(s): return (OUT / f'client-{s}{runs[s]}.log').read_text(encoding='utf-8', errors='replace')
class Game:
    "a game started by the package's own start file, whose words go into the client's log"
    def __init__(s, c, **k): s.sh = sp.Popen(c, **k); s.pid = 0; s.returncode = None
    def look(s):
        if not s.pid:
            r = sp.run(['pgrep', '-P', str(s.sh.pid), '-x', 'space-scuffle'], capture_output=True, text=True).stdout.split(); s.pid = int(r[0]) if r else 0
        return s.pid
    def poll(s): s.returncode = s.sh.poll(); return s.returncode
    def wait(s, to=None): s.returncode = s.sh.wait(to); return s.returncode
    def kill9(s): os.kill(s.pid, signal.SIGKILL)
    def kill(s):
        "the start file first, so that it adds nothing to a log"
        s.sh.kill()
        if s.look():
            try: os.kill(s.pid, signal.SIGKILL)
            except ProcessLookupError: pass
START = 'play.command' if back.OS == 'mac' else 'play'
def client(s, address=None, extra=(), mode=(), keep=False, volume=None):
    home = OUT / f'home-{s}{ROUND[0]}'; e = dict(os.environ, RUST_BACKTRACE='1', NO_COLOR='1', **ENV[s]); runs[s] += 1; mark[s] = 0
    conf = {'win': home, 'mac': home / 'Library/Application Support', 'x11': home / '.config'}[back.OS] / 'space-scuffle'
    if back.OS == 'win': e.update(APPDATA=str(home), LOCALAPPDATA=str(home / 'local'))
    else: e.update(HOME=str(home)); [e.pop(k) for k in list(e) if k.startswith('XDG_') or k == 'WAYLAND_DISPLAY']
    if (address or s == 'h') and not keep:
        conf.mkdir(parents=True, exist_ok=True); text = dict(faction='standard_automaton', name=NAMES[s], page='host' if s == 'h' else 'join')
        text.update(dict(map=f'maps/{a.map}.scmap.ron', port=str(a.port)) if s == 'h' else dict(address=address))
        if volume: text['volume'] = volume
        (conf / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in text.items()) + '}')
    exe = a.package / START
    c = [str(exe), *mode, '--net-record', str(OUT / f'rec-{s}')] + a.client + list(extra)
    b = time.time(); procs[s] = Game(c, cwd='/', env=e, stdin=sp.DEVNULL, stdout=open(OUT / f'client-{s}{runs[s]}.log', 'wb'), stderr=sp.STDOUT)
    q = procs[s]; e = time.time() + 30
    while not q.look() and time.time() < e: time.sleep(.1)
    w = back.Win(q.pid); wins[s] = w
    if not until(f'window {s}', lambda: 'Settings are kept' in log(s) and w.find(), 180): desktop('d-no-window'); finish(2)
    say('START', s, 'window and settings after %.2f s' % (time.time() - b)); desktop(f'd-start-{s}{runs[s]}')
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
        if back.OS == 'mac': sp.run(['screencapture', '-x', str(OUT / f'{n}.png')])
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
def surrender():
    rest('h'); draw('j'); W(2)
    step('j', 1245, 12, lambda: gold_at('j', 640, 186), 'menu', wait=25); shot('menu', 'j')
    step('j', 640, 148, lambda: gold_at('j', 640, 148) and not gold_at('j', 640, 186), 'Surrender', wait=25); shot('sure', 'j')
    step('j', 640, 186, lambda: 'recorded in' in fresh('j') or not gold_at('j', 640, 148), 'Yes, surrender', wait=30)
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
    if back.OS != 'win': return time.sleep(.12 * n)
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
        shift = c.isupper()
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
def offered(s='j'): return next((g for g in golds(wins[s].shot()) if g[2] > 200 and 200 < g[1] < 560 and g[0] < 1000), None)
def nothing(s):
    "a click on empty ground: nothing is chosen any more"
    back.focus(wins[s]); mouse(s, 1050, 470) if s == 'j' else mouse(s, 640, 480)
def both(): return ' '.join(f'{s} {clock(s)}' for s in 'hj')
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

HOSTAT = () if back.OS == 'mac' else ('--net-host-address', f'127.0.0.1:{a.port}'); bots = {}
def logs(s, n=0):
    d = OUT / f'home-{s}{ROUND[0]}' / {'mac': 'Library/Application Support', 'x11': '.config'}[back.OS] / 'space-scuffle'; L = sorted(d.glob('log-*.txt')); say('LOG FILES of', s, [x.name for x in L]); t = L[-1].read_text(errors='replace') if L else ''
    keep = [l for l in t.splitlines() if re.search(r'AdapterInfo|Window:|match|player|WARN|ERROR|session|side ', l, re.I)]; [say('  |', l[:300]) for l in (keep[-n:] if n else keep)]
def clear():
    for s, q in procs.items():
        if q.poll() is None: q.kill(); q.wait(); say('killed', s)
    procs.clear()
def begin(tag, map_):
    "both programs new with fresh homes, Host, Join, Accept, both worlds on the screen"
    clear(); time.sleep(2); ROUND[0] = '-' + tag; a.map = map_; client('h', extra=HOSTAT); client('j', f'127.0.0.1:{a.port}'); shot(tag + '-setup')
    return again(tag)
def again(tag):
    for s in 'hj': mark[s] = len(log(s))
    n = {s: log(s).count('Orders take') for s in 'hj'}
    step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(1); step('j', *GO, lambda: not gold_at('j', *GO), 'Join'); W(2); shot(tag + '-asks', 'j'); t0 = accept()
    if not until('both worlds', lambda: all(log(s).count('Orders take') > n[s] and clock(s) is not None for s in 'hj'), 200): desktop('d-stuck'); shot('x-no-world'); return False
    say('both show the map %.1f s after Accept' % (time.time() - t0)); shot(tag + '-world'); return True
def result(tag):
    "the words of the end at both, the log files, and back to the setup"
    W(3); shot(tag + '-end'); desktop('d-' + tag + '-end'); until('the end in both logs', lambda: all('match is over' in fresh(s) for s in 'hj'), 40, gone=False)
    for s in 'hj': logs(s)
    to_setup(); until('records', lambda: all('recorded in' in fresh(s) for s in 'hj'), 40, gone=False); shot(tag + '-setup-again'); say('records', [str(x.name) + ' %d' % x.stat().st_size for x in OUT.glob('rec-*/*')])
def sure_surrender():
    draw('j'); W(1); step('j', 1245, 12, lambda: gold_at('j', 640, 186), 'menu'); shot('menu', 'j')
    step('j', 640, 148, lambda: gold_at('j', 640, 148) and not gold_at('j', 640, 186), 'Surrender'); shot('sure', 'j')
    step('j', 640, 186, lambda: 'recorded in' in fresh('j') or not gold_at('j', 640, 148), 'Yes, surrender')
def ask(s, line): b = bots[s]; b.stdin.write(line + '\n'); b.stdin.flush(); return b.stdout.readline().strip()
def over(): return any('match is over' in fresh(s) for s in 'hj')
def whole():
    "the package as it is; both build for some minutes, the armies meet, Ada's army destroys everything of Ben's"
    if not begin('whole', 'sunken_quarry'): return
    for s in 'hj':
        e = dict(os.environ, PID=str(procs[s].pid), WID=str(wins[s].h), SIDE=s, SLOW='1.4', PLAIN_F='1', OUT=str(OUT), PYTHONIOENCODING='utf-8')
        bots[s] = sp.Popen([sys.executable, '-u', str(Path(__file__).parent / 'bot.py')], env=e, cwd=Path(__file__).parent, stdin=sp.PIPE, stdout=sp.PIPE, stderr=open(OUT / f'bot-{s}.log', 'w'), text=True, encoding='utf-8')
    b = time.time(); last = 0; n = 1; goal = a.minutes * 60; k = 0; met = 0; SPOTS = [(81.5, 82.5), (81, 88), (73, 87), (70, 92), (63, 92), (87, 71), (92, 74), (78, 74), (67, 80), (72, 72), (90, 90), (65, 90)]
    while time.time() < b + a.wall and not over():
        for s, secs in (('h', 30 if last < goal else 10), ('j', 16 if last < a.idle else 0)):
            if not secs: continue
            r = ask(s, f'turn {secs}'); m = re.match(r'done (\S+) (\d+) (-?\d+) (.*)', r)
            if m and int(m[3]) > 0: last = int(m[3])
            say(s, r, '| game/wall %.2f' % (last / max(1, time.time() - b)))
            if any(q.poll() is not None for q in procs.values()): return say('CLIENT GONE', {s: q.poll() for s, q in procs.items()})
        if last >= n * 60: shot(f'whole-minute{n}'); n = last // 60 + 1
        if last >= goal and not over():
            if not met and a.weak: met = 1; say('both armies to the middle', ask('h', "do amove(48,48); key('F1')"), ask('j', "do amove(48,48); key('F1')")); [(W(5), ask('h', "do look(48,48)"), shot(f'fight-{i}')) for i in range(5)]; continue
            x, z = SPOTS[k % len(SPOTS)]; k += 1; say('Ada attacks', x, z, ask('h', f"do amove({x},{z}); look({x},{z})"))
            if k > 3 and k % 2: say('Space, and there', ask('h', "do key('F5'); key('space'); W(.6); key('q'); W(.2); cl(640,300)")); W(6); shot(f'attack-{k}', 'h')
    if not over(): say('NO END BY DESTRUCTION: Ben gives up'); sure_surrender()
    for q in bots.values(): q.kill()
    bots.clear(); result('whole'); say('winner in Ada\'s log and in Ben\'s, above')
def pace(what, secs):
    c = clock('h'); t = time.time(); time.sleep(secs); d = clock('h'); say('PACE', what, c, '->', d, 'in %.0f s' % (time.time() - t))
def surrendered():
    "both windows open, then the one and the other minimised, hidden and covered, for the pace; Ben gives up"
    if not begin('sur', 'twin_terraces'): return
    for s in 'hj': workers(s, MINE[s])
    pace('both open', 20)
    wins['j'].minimise(); pace('Ben minimised', 45); shot('ben-was-minimised'); wins['h'].minimise(); wins['j'].minimise(); time.sleep(40); shot('both-were-minimised'); say('clocks', both())
    back.focus(wins['j']); wins['j'].key('cmd', 1); wins['j'].key('h', 1); time.sleep(.1); wins['j'].key('h', 0); wins['j'].key('cmd', 0); pace('Ben hidden by Cmd+H', 40)
    shot('sur-before'); [mark.update({s: len(log(s))}) for s in 'hj']; sure_surrender(); result('sur')
NAME = os.environ.get('USER') or Path.home().name
def tail(s, what, n=9):
    "the newest log of s, its last lines word for word, and whether a user's name is in it"
    d = OUT / f'home-{s}{ROUND[0]}' / {'mac': 'Library/Application Support', 'x11': '.config'}[back.OS] / 'space-scuffle'; L = sorted(d.glob('log-*.txt'))
    x = L[-1].read_text(errors='replace'); say('LOG', what, s, [f.name for f in L], 'files beside it', sorted(f.name for f in d.iterdir() if f not in L)); [say('  |', l[:300]) for l in x.splitlines()[-n:]]
    say('  words that name the user:', [w for w in ('/Users/', '/home/', NAME, NAMES[s], 'Jürgen') if w in x]); (OUT / f'log-{what}-{s}.txt'.replace(' ', '-')).write_text(x)
def said(s):
    "what the start file has written after the game's own words"
    x = log(s).splitlines(); k = [n for n, l in enumerate(x) if not re.match(r'\S*\d{4}-\d\d-\d\dT', l)]; say('START FILE of', s, 'says:'); [say('  >', x[n][:400]) for n in k if x[n].strip()]
def cmd_q(s): w = wins[s]; w.key('cmd', 1); time.sleep(.1); w.key('q', 1); time.sleep(.1); w.key('q', 0); w.key('cmd', 0)
def red(s):
    w = wins[s]; w.find(); w.at = (w.b['X'] + 20, w.b['Y'] + 14); w.mouse(back.Q.kCGEventMouseMoved, 0); time.sleep(.5); w.button(1, 1); time.sleep(.1); w.button(1, 0)
def closes(s): wins[s].raise_(); sp.run(['xdotool', 'key', 'alt+F4'])
def leaves(tag, s, how):
    "s closes the game in the match; what the other one reads; the log; what the next start of s offers"
    o = 'j' if s == 'h' else 'h'
    if not begin(tag, 'twin_terraces'): return
    time.sleep(15); shot(tag + '-before'); draw(s); W(1); t = time.time(); how(s) if back.OS == 'mac' else closes(s); e = time.time() + 20
    while procs[s].poll() is None and time.time() < e: time.sleep(.1)
    say(NAMES[s] + "'s program: code", procs[s].poll(), 'after %.1f s' % (time.time() - t))
    if procs[s].poll() is None: return say('IT DID NOT CLOSE')
    said(s); procs.pop(s); tail(s, tag + ' closed'); draw(o); W(6); shot(tag + '-other-reads', o); tail(o, tag + ' other', 4)
    client(s, keep=True, extra=HOSTAT if s == 'h' else ()); W(4); draw(s); W(1); say('OFFERED after', tag, ':', offered(s)); shot(tag + '-next-start', s); tail(s, tag + ' next start', 3)
def killed(tag, s):
    "the game of s is killed in the match and comes back by the offer; then Ben gives up"
    o = 'j' if s == 'h' else 'h'
    if not begin(tag, 'twin_terraces'): return
    for x in 'hj': workers(x, MINE[x])
    time.sleep(20); shot(tag + '-before'); q = procs.pop(s); q.kill9(); say('KILLED', s, 'the start file ends with', q.wait(20)); W(1); said(s); tail(s, tag + ' killed', 5); draw(o); W(6); shot(tag + '-other-waits', o)
    client(s, keep=True, extra=HOSTAT if s == 'h' else ()); draw(s); g = until('the offer', lambda: offered(s), 60); W(1); shot(tag + '-offer', s)
    if not g: return say('NO OFFER')
    step(s, g[0], g[1], lambda: not offered(s), 'Back into the match'); k = time.time()
    if not until('plays again', lambda: 'Orders take' in log(s) and clock(s) is not None, 200): return shot('x-not-back')
    say('PLAYS AGAIN %.1f s after Back' % (time.time() - k)); time.sleep(8); shot(tag + '-back'); say('clocks', both()); time.sleep(8); say('clocks 8 s later', both())
    [mark.update({x: len(log(x))}) for x in 'hj']; sure_surrender(); result(tag); tail('h', tag + ' end', 6); tail('j', tag + ' end', 6)
def short():
    "host and join, a minute of play, Ben gives up"
    if not begin('short', 'twin_terraces'): return
    for s in 'hj': workers(s, MINE[s])
    for s in 'hj': back.focus(wins[s])
    for n in range(4): time.sleep(16); say('clocks', both())
    shot('short-minute'); [mark.update({s: len(log(s))}) for s in 'hj']; sure_surrender(); result('short'); tail('h', 'short end', 6); tail('j', 'short end', 6)
import traceback
if back.OS == 'mac': back.widen()
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC); threading.Thread(target=sample, daemon=True).start()
for name, f in (('hq', lambda: leaves('hq', 'h', cmd_q)), ('jq', lambda: leaves('jq', 'j', cmd_q)), ('hr', lambda: leaves('hr', 'h', red)), ('jr', lambda: leaves('jr', 'j', red)), ('jk', lambda: killed('jk', 'j')), ('hk', lambda: killed('hk', 'h')), ('whole', whole), ('short', short)):
    if name in SC:
        say('SCENE', name, '-', f.__doc__)
        try: f()
        except Exception: say('ERROR in', name, traceback.format_exc()); [shot('x-error', s) for s in procs]
if 'shell' in SC: shell(globals())
notes(); clear(); finish(0)
