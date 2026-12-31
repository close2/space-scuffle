"""windows-9: the fixes of e56bb158c looked at in its package. w9.py PACKAGE OUT --scenes a,b"""
import argparse, os, re, shutil, subprocess as sp, sys, threading, time
from pathlib import Path
import back, ocr, road
import numpy as np
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path)
p.add_argument('--scenes', default='f2,ipv6,crash,late'); p.add_argument('--slow', type=float, default=1); p.add_argument('--quick', action='store_true')
p.add_argument('--rounds', type=int, default=4); p.add_argument('--idle', type=float, default=60); p.add_argument('--weak', action='store_true'); p.add_argument('--port', type=int, default=7250); p.add_argument('--map', default='twin_terraces'); p.add_argument('client', nargs='*'); a = p.parse_args(); SC = a.scenes.split(',')
OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time()
NAMES = dict(h='Ada', j='Ben'); GO = (1068, 601); SPOT = (620, 280); procs, wins, runs, mark, ENV = {}, {}, dict(h=0, j=0), dict(h=0, j=0), dict(h={}, j={})
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()) + '.%03d' % (time.time() % 1 * 1000), '%7.1f' % (time.time() - T0), *x, flush=True)
def W(s): time.sleep(s * a.slow)
def log(s): return (OUT / f'client-{s}{runs[s]}.log').read_text(encoding='utf-8', errors='replace')
USERS = dict(h='Jürgen Müller', j="Zoë O'Brien")
def base(s): return Path(os.environ.get('SystemDrive', 'C:') + '/Users') / USERS[s] if back.OS == 'win' else OUT / f'home-{s}'
def conf(s): return base(s) / {'win': 'AppData/Roaming', 'mac': 'Library/Application Support', 'x11': '.config'}[back.OS] / 'space-scuffle'
def envof(s):
    h = base(s); e = dict(os.environ, NO_COLOR='1', **ENV[s])
    if back.OS == 'win': e.update(USERPROFILE=str(h), USERNAME=USERS[s], APPDATA=str(h / 'AppData' / 'Roaming'), LOCALAPPDATA=str(h / 'AppData' / 'Local'))
    else: e.update(HOME=str(h)); [e.pop(k) for k in list(e) if k.startswith('XDG_') or k == 'WAYLAND_DISPLAY']
    return e
def logs(s): return sorted(conf(s).glob('log-*.txt'))
def keep(tag, sides='hj'):
    "the log files of the game itself, for the artifact"
    for s in sides:
        for f in logs(s): (OUT / 'logs').mkdir(exist_ok=True); shutil.copy(f, OUT / 'logs' / f'{tag}-{s}-{f.name}')
def client(s, address=None, extra=(), mode=('--play',), keep=False, volume=None):
    e = envof(s); runs[s] += 1; mark[s] = 0
    if not keep:
        shutil.rmtree(base(s) / 'AppData' if back.OS == 'win' else base(s), ignore_errors=True); conf(s).mkdir(parents=True); (base(s) / 'AppData/Local').mkdir(parents=True, exist_ok=True); text = dict(faction='standard_automaton', name=NAMES[s], page='host' if s == 'h' else 'join')
        text.update(dict(map=f'maps/{a.map}.scmap.ron', port=str(a.port)) if s == 'h' else dict(address=address or ''))
        (conf(s) / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in text.items()) + '}', encoding='utf-8')
    exe = a.package / ('space-scuffle.exe' if back.OS == 'win' else 'space-scuffle')
    c = [str(exe), *mode, '--net-record', str(OUT / f'rec-{s}')] + a.client + list(extra)
    b = time.time(); procs[s] = sp.Popen(c, cwd=a.package, env=e, stdin=sp.DEVNULL, stdout=open(OUT / f'client-{s}{runs[s]}.log', 'wb'), stderr=sp.STDOUT)
    w = back.Win(procs[s].pid); wins[s] = w
    if not until(f'window {s}', lambda: 'Settings are kept' in log(s) and w.find(), 180, gone=False): desktop('d-no-window'); raise RuntimeError('no window')
    W(2); w.place(*((0, 0) if s == 'h' else SPOT)); W(.5); say('START', s, runs[s], 'window after %.1f s' % (time.time() - b))
def finish(code):
    for s, q in procs.items():
        if q.poll() is None: q.kill(); say('killed at the end', s)
        else: say('exit code', s, q.returncode)
    say('end', code); os._exit(code)
def until(what, f, to, gone=False):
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
def hide(*x): [wins[k].minimise() for k in x if k in procs and procs[k].poll() is None]
INMATCH = [False]
def shot(name, sides='hj'):
    for s in sides:
        if INMATCH[0] and len(sides) == 2: hide('j' if s == 'h' else 'h')
        if s in procs and procs[s].poll() is not None: say('no picture of', s, 'which is gone'); continue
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
SYS = Path(os.environ.get('SystemRoot', '/')) / 'System32'; VK = Path(os.environ.get('VKDIR', '.')); KHR = r'SOFTWARE\Khronos\Vulkan'
def tidy(q):
    if back.OS == 'win': sp.run(['taskkill', '/F', '/T', '/PID', str(q.pid)], capture_output=True)
    else: q.kill()
    try: q.wait(15)
    except sp.TimeoutExpired: say('still there after the kill', q.pid)
def clear():
    for q in procs.values(): tidy(q)
    procs.clear()
def values(kind, *files):
    "what the registry lists for the loader; an elevated program's variables are not heard by it"
    if back.OS != 'win': return say('registry', kind, files)
    import winreg as r
    k = r.CreateKeyEx(r.HKEY_LOCAL_MACHINE, KHR + '\\' + kind, 0, r.KEY_ALL_ACCESS | r.KEY_WOW64_64KEY)
    while True:
        try: r.DeleteValue(k, r.EnumValue(k, 0)[0])
        except OSError: break
    for f in files: r.SetValueEx(k, str(f), 0, r.REG_DWORD, 0)
def loader(there):
    if back.OS != 'win': return
    f = SYS / 'vulkan-1.dll'
    if there and not (f.exists() and f.stat().st_size == (VK / 'vulkan-1.dll').stat().st_size): shutil.copy(VK / 'vulkan-1.dll', f)
    elif f.exists(): f.unlink()
    say('LOADER in System32:', f.exists())
def icd(what):
    "the driver the loader finds"
    d = OUT / 'icd'; d.mkdir(exist_ok=True); j = '{"file_format_version": "1.0.1", "ICD": {"api_version": "1.3.0", "library_path": "%s"}}'
    (d / 'nothing.json').write_text(j % '.\\\\gone.dll'); (d / 'garbage.json').write_text('{"file_format_version": "1.0.1", "ICD": {'); (d / 'nodll.json').write_text(j % '.\\\\text.dll'); (d / 'text.dll').write_text('this is no program')
    f = dict(none=[], absent=[d / 'there-is-no-such-file.json'], nothing=[d / 'nothing.json'], garbage=[d / 'garbage.json'], nodll=[d / 'nodll.json'], lvp=[VK / 'lvp_icd.x86_64.json'], dzn=[VK / 'dzn_icd.x86_64.json'])[what]
    values('Drivers', *f); say('DRIVER of the loader:', what)
def fake(on): values('ImplicitLayers', *([VK / 'ssfake.json'] if on else []))
# ---- windows-8
import random, socket
def new(): clear(); time.sleep(1); ROUND[0] = ''
def crash(pid):
    "a crash inside the game: a thread that begins at an address where nothing is"
    if back.OS != 'win': os.kill(pid, 11); time.sleep(.5); os.kill(pid, 11); return      # Rust's handler takes the first one
    k = back.ctypes.WinDLL('kernel32', use_last_error=True); c = back.ctypes; k.OpenProcess.restype = c.c_void_p; k.CreateRemoteThread.restype = c.c_void_p
    k.CreateRemoteThread.argtypes = [c.c_void_p, c.c_void_p, c.c_size_t, c.c_void_p, c.c_void_p, c.c_ulong, c.c_void_p]
    h = k.OpenProcess(0x1FFFFF, False, pid); say('CRASH thread', bool(k.CreateRemoteThread(h, None, 0, 0x10, None, 0, None)), c.get_last_error())
def xbutton(s):
    "the X of the window's title bar"
    w = wins[s]
    if back.OS != 'win': (back.focus(w), sp.run(['xdotool', 'key', 'alt+F4'])); return
    r = back.wt.RECT(); back.focus(w); back.u.GetWindowRect(back.wt.HWND(w.h), back.ctypes.byref(r)); back.u.SetCursorPos(r.right - 31, r.top + 14); time.sleep(.8); w.button(1, 1); time.sleep(.15); w.button(1, 0)
def tailof(s, n=4):
    f = logs(s); say('LOGFILES', s, [x.name for x in f]); [say('   |', l[:400]) for l in (f[-1].read_text(encoding='utf-8', errors='replace').splitlines()[-n:] if f else ['NO FILE'])]
def gone(s, to=30):
    try: c = procs[s].wait(to); say('ended', s, 'code 0x%X' % (c & 0xFFFFFFFF)); return c
    except sp.TimeoutExpired: say('STILL RUNS', s)
def linked(s): return 'Orders take' in log(s)
def lan():
    k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.connect(('192.0.2.1', 9)); ip = k.getsockname()[0]; k.close(); return ip
def host_up(): step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(.5)
def join_up(): draw('j'); step('j', *GO, lambda: not gold_at('j', *GO), 'Join')
def t_asked(): return [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and x[0] < 940 and not gold_at('h', *GO)] if back.focus(wins['h']) is not None else None
class Cut(road.Road):
    "the road that can be cut and mended"
def match(tag, tries=2, work=True):
    "a match through a road that can be cut; both windows hidden while they load, since two at once draw a picture in three seconds here"
    global ROAD
    for n in range(tries):
        INMATCH[0] = False; new(); ROAD = ROAD or Cut(['127.0.0.1'], a.port + 1, ('127.0.0.1', a.port), OUT / 'road.csv'); ROAD.go('127.0.0.1'); client('h'); client('j', f'127.0.0.1:{a.port + 1}'); host_up(); join_up(); t0 = accept()
        until('the link', lambda: linked('h') and linked('j'), 30); INMATCH[0] = True; hide('h', 'j')
        if until('both worlds', lambda: all('A match begins' in log(s) and procs[s].poll() is None for s in 'hj'), 150): break
        shot(f'{tag}-x-no-world')
    else: raise RuntimeError('no world')
    say('MATCH', tag, 'both worlds %.0f s after Accept' % (time.time() - t0)); going()
    for s in 'hj' if work else '': workers(s, MINE[s]); hide(s)
    run(10)
ROAD = None
def going(least=4, to=240):
    "until both matches have left the loading screen: a match that is left at tick 0 is none"
    def both():
        got = []
        for s in 'hj': hide('j' if s == 'h' else 'h'); got.append(clock(s)); hide(s)
        time.sleep(1); return all(c is not None and c >= least for c in got) and got
    say('clocks', until('the clocks go', both, to))
def ends(tag, order='jh'):
    "the words on both sides, both logs, then a normal exit"
    for s in order:
        if s in procs and procs[s].poll() is None: look(s, f'{tag}-END')
    for s in 'hj': say(tag, 'log of', s); tailof(s, 5)
    say('records', [f'{x.parent.name}/{x.name} {x.stat().st_size}' for x in sorted(OUT.glob('rec-*/*'))]); keep(tag)
def menu(s):
    wins['j' if s == 'h' else 'h'].minimise(); draw(s); W(1); step(s, 1245, 12, lambda: [g for g in golds(wins[s].shot()) if 150 < g[1] < 230 and g[2] > 200 and abs(g[0] - 640) < 30], 'menu', wait=60, tries=3)
def big(s): return next((g for g in golds(wins[s].shot()) if g[2] > 200 and abs(g[0] - 640) < 30 and g[1] < 240), None)
def out_by(s, tag, up):
    "the menu, the button `up` pixels above Keep playing, then Yes"
    menu(s); shot(f'{tag}-menu', s); y = big(s)[1]; step(s, 640, y - up, lambda: (big(s) or (0, y))[1] < y - 20, 'the question', wait=40, tries=3); shot(f'{tag}-sure', s)
    y = big(s)[1]; step(s, 640, y + up, lambda: not big(s), 'Yes', wait=40, tries=3); W(4); shot(f'{tag}-after', s)
def leave_match(s, tag): out_by(s, tag, 76)
def give_up(s, tag): out_by(s, tag, 38)
def leave_program(s): xbutton(s); gone(s)
def offered(s='j'): return next((g for g in golds(wins[s].shot()) if g[2] > 200 and g[1] < 560 and g[0] < 1000), None)
def way_back(s, tag, press_=True):
    hide('j' if s == 'h' else 'h'); client(s, keep=True); g = until('the offer', lambda: back.focus(wins[s]) is not None and offered(s), 60); W(1); shot(f'{tag}-offer', s)
    if g and press_: step(s, g[0], g[1], lambda: not offered(s), 'Back into the match')
    return g
# ---- windows-9
import traceback
CARD = dict(SSFAKE='card')
def list_open(w): x = np.asarray(w.shot().convert('RGB')).astype(int)[588:614, 215:305]; return (x[..., 0] - x[..., 2]).mean() > 25
CONSOLES = []
def console(pid, tag):
    r = sp.run([sys.executable, str(Path(__file__).with_name('readcon.py')), str(pid)], capture_output=True, creationflags=sp.CREATE_NO_WINDOW, timeout=60)
    t = r.stdout.decode('utf-8', 'replace'); (OUT / f'console-{tag}.txt').write_text(t + r.stderr.decode('utf-8', 'replace'), encoding='utf-8'); CONSOLES.append(tag)
    say('CONSOLE', tag, 'lines', len(t.splitlines()), r.stderr.decode('utf-8', 'replace')[:200])
    lines = [l for l in t.splitlines() if l.strip()]; game = [l for l in lines if re.match(r'\S*\d{4}-\d\d-\d\dT', l)]; own = [l for l in lines if l not in game]
    say('  the game\'s own log lines in it', len(game), '; other lines', len(own)); [say('   >', l[:260]) for l in own[-30:]]
def logline(tag):
    f = logs('j'); say('LOGFILES', tag, [x.name for x in f])
    for x in f:
        t = x.read_text(encoding='utf-8', errors='replace').splitlines(); say('  ', x.name, 'lines', len(t), '; with "ended with code":', [l for l in t if 'ended with code' in l], '; last:', repr(t[-1][-200:] if t else ''))
def bat_scene():
    "play.bat as a double click starts it, in the folder of Zoë O'Brien: two real crashes, then two normal ends"
    if back.OS != 'win': return say('bat: Windows only')
    import psutil
    clear(); s = 'j'; shutil.rmtree(base(s) / 'AppData', ignore_errors=True); (base(s) / 'AppData/Local').mkdir(parents=True, exist_ok=True); conf(s).parent.mkdir(parents=True, exist_ok=True)
    e = envof(s); e.pop('RUST_BACKTRACE', None); full = str(a.package / 'play.bat'); say('package under the player folder:', str(a.package).startswith(str(base(s))))
    for tag, how, crashes in (('crash1', '/c', True), ('crash2', '/c', True), ('normal-k', '/k', False), ('normal-c', '/c', False)):
        q = sp.Popen(f'cmd {how} ""{full}""', cwd=a.package, env=e, creationflags=sp.CREATE_NEW_CONSOLE)
        def there():
            for p in psutil.Process(q.pid).children(recursive=True) if q.poll() is None else []:
                try:
                    if p.name().startswith('space-scuffle'): w = back.Win(p.pid); return (w, p) if w.find() else None
                except psutil.Error: pass
        r = until('the window', there, 90)
        if not r: desktop(f'bat-{tag}-none'); console(q.pid, tag); tidy(q); continue
        w, p = r; wins[s] = w; procs[s] = q; until('the start screen', lambda: back.focus(w) is not None and gold_at(s, *GO), 90); W(3); say('BAT', tag, 'start screen')
        if tag == 'normal-k': step(s, 261, 601, lambda: list_open(w), 'Controls', wait=8); W(2); shot('controls', s); click(s, 261, 601); W(1)
        if crashes: crash(p.pid)
        else: click(s, 144, 601)
        try: say('game ended', tag, 'code', p.wait(60))
        except psutil.TimeoutExpired: say('STILL RUNS', tag)
        time.sleep(5); open_ = q.poll() is None; say('BLACK WINDOW', tag, 'open' if open_ else 'closed, code %s' % q.returncode)
        if open_: desktop(f'bat-{tag}'); console(q.pid, tag)
        tidy(q); logline(tag); time.sleep(2)
    for f in logs('j'): (OUT / 'logs').mkdir(exist_ok=True); shutil.copy(f, OUT / 'logs' / f'bat-{f.name}')
    procs.clear()
def journal(s, tag, after=None):
    "what the journal wrote; with `after`, only the lines behind the first one that holds it"
    f = logs(s); t = f[-1].read_text(encoding='utf-8', errors='replace').splitlines() if f else []
    t = [l for l in t if 'journal' in l or 'ended' in l or 'session' in l]
    if after: k = next((n for n, l in enumerate(t) if after in l), None); t = t[k:] if k is not None else ['(no line with %r)' % after]
    say('JOURNAL', tag, s); [say('   |', l[28:300]) for l in t[-25:] if 'a picture took' not in l]; return t
def next_start(s, tag, secs=25):
    "a new start of the same player: is a way back offered?"
    client(s, keep=True); until('the start screen', lambda: back.focus(wins[s]) is not None and gold_at(s, *GO), 90); e = time.time() + secs; seen = None
    while time.time() < e: back.focus(wins[s]); seen = seen or offered(s); time.sleep(1)
    shot(f'{tag}-next-start', s); say('NEXT START', tag, 'OFFERED' if seen else 'offers nothing (watched %d s)' % secs, 'tickets', [x.name for x in conf(s).rglob('*') if x.is_file() and not x.name.startswith('log-')])
def f2():
    "the X of the window in a match, then the closer's next start"
    match('f2', work=False); say('tickets in the match', [x.name for x in conf('j').rglob('*') if x.is_file() and not x.name.startswith('log-')]); draw('j'); W(1); say('closing at clock', clock('j')); shot('f2-before-X', 'j'); draw('j'); xbutton('j'); gone('j'); tailof('j', 6); journal('j', 'f2-closer'); procs.pop('j'); draw('h'); W(6); shot('f2-friend', 'h'); journal('h', 'f2-friend')
    next_start('j', 'f2'); journal('j', 'f2-next'); keep('f2'); procs['j'].kill()
def killed():
    "a killed game is offered its match and gets back in"
    match('killed'); run(10); procs['j'].kill(); gone('j'); journal('j', 'killed-before'); tailof('j', 2); procs.pop('j'); draw('h'); W(8); shot('killed-waits', 'h'); g = way_back('j', 'killed'); say('OFFERED' if g else 'NOT OFFERED')
    r = until('plays again', lambda: 'back in its match' in log('j'), 200); say('BACK' if r else 'NOT BACK'); W(3); shot('killed-back'); say('clocks', [clock(x) for x in 'hj']); run(15); give_up('h', 'killed'); W(6); ends('killed', 'hj')
    [journal(x, 'killed') for x in 'hj']; [leave_program(x) for x in 'hj']; keep('killed')
def cut(secs, tag):
    ROAD.go(None); say('CUT', tag); time.sleep(secs); shot(tag + '-cut'); ROAD.go('127.0.0.1'); say('MENDED', tag); time.sleep(8); shot(tag + '-mended')
def f4(tag='f4'):
    "the line comes and goes while the match runs, then again once the result is there, and at last the friend's game is killed"
    match('f4'); run(5); cut(15, 'f4-running'); run(8); [journal(x, 'f4-running') for x in 'hj']; give_up('j', 'f4'); W(6)
    until('both results', lambda: all('The match is over' in log(x) for x in 'hj'), 90); [look(x, 'f4-result') for x in 'hj']; W(3)
    cut(20, 'f4-over'); run(10); ROAD.go(None); say('CUT, then the friend is killed'); time.sleep(6); procs['j'].kill(); gone('j'); procs.pop('j'); ROAD.go('127.0.0.1'); time.sleep(20); draw('h'); W(2); shot('f4-alone', 'h')
    for x in 'hj':
        t = journal(x, 'f4-after-the-result', after='The match is over'); say('F4', tag, x, 'lines after the result with interrupted/goes on:', [l[28:] for l in t if 'interrupted' in l or 'goes on' in l])
    keep(tag); leave_program('h'); clear()
def f4old():
    "does the same road show the fault with the package that had it?"
    new_ = a.package
    try: a.package = Path(os.environ['OLD']); say('OLD PACKAGE', a.package.name); f4('f4old')
    finally: clear(); a.package = new_
def place(s, name):
    w = wins[s]; w.move(640, 300); sync(s, 3); W(1); im = w.shot(); nshot[0] += 1; im.save(OUT / f'{nshot[0]:02}-places-{name}.png'); return np.asarray(im.convert('RGB').crop((0, 40, 1280, 500))).astype(int)
def pan(s, keys, secs):
    w = wins[s]; [w.key(k, 1) for k in keys]; time.sleep(secs); [w.key(k, 0) for k in keys]; sync(s, 3); W(1)
def key(s, k, m=None):
    if m: combo(s, m, k)
    else: press(s, k, h=.3); sync(s, 3)
    W(1.5)
def places():
    "Ctrl+F1 stores a place, Shift+F1 and F1 look at it"
    clear(); ROUND[0] = '-places'; s = 'h'; client(s, mode=('--skirmish',)); z = until('the match', lambda: ocr.read(wins[s].shot())['ok'], 300); back.focus(wins[s])
    until('the ground is drawn', lambda: np.asarray(wins[s].shot().convert('RGB').crop((0, 40, 1280, 500))).mean() > 60, 240); W(8)
    P = {}; d = lambda x, y: round(float(np.abs(P[x] - P[y]).mean()), 1)
    P['A'] = place(s, 'A-start'); P['A2'] = place(s, 'A-again'); key(s, 'F1', 'ctrl'); pan(s, 'ds', 2.0); P['B'] = place(s, 'B-panned')
    key(s, 'F1', 'shift'); P['C'] = place(s, 'C-after-shiftF1'); pan(s, 'ds', 2.0); P['D'] = place(s, 'D-panned'); key(s, 'F1'); P['E'] = place(s, 'E-after-F1')
    pan(s, 'ds', 1.2); P['F'] = place(s, 'F-panned'); key(s, 'F1', 'ctrl'); P['G'] = place(s, 'G-after-ctrlF1'); pan(s, 'd', 2.0); P['H'] = place(s, 'H-panned'); key(s, 'F1'); P['I'] = place(s, 'I-after-F1')
    say('PLACES two pictures of one place differ by', d('A', 'A2'), '; panned away', d('A', 'B'), d('A', 'D'))
    say('PLACES Shift+F1 after Ctrl+F1: to the stored place', d('C', 'A'), 'from where it was', d('C', 'B'), '; F1 later: to the stored place', d('E', 'A'), 'from where it was', d('E', 'D'))
    say('PLACES Ctrl+F1 at a new place: the view stays', d('G', 'F'), '; F1 goes to the new place', d('I', 'F'), 'not the old', d('I', 'A'), 'away before', d('H', 'F'))
    procs[s].kill(); gone(s); procs.clear()
ARMY = '/*w9*/\n (slug: "pulse_bot", count: 8), (slug: "rhino_beetle", count: 2), (slug: "railgun_crawler", count: 2),'
def whole():
    "a whole match to the result on both sides, with small armies added in the unpacked files"
    f = Path(os.environ.get('SPACE_SCUFFLE_ASSETS', a.package / 'assets')) / 'catalog/start_loadouts.ron'; t = f.read_text(encoding='utf-8'); i = t.index('slug: "standard_automaton"'); k = t.index('units: [', i) + 8
    f.write_text(t[:k] + ARMY + t[k:], encoding='utf-8', newline='\n'); (OUT / 'changed').mkdir(exist_ok=True); shutil.copy(f, OUT / 'changed' / f.name)
    match('whole')
    for s in 'hj': wins['j' if s == 'h' else 'h'].minimise(); draw(s); sync(s, 3); press(s, 'F5'); sync(s); press(s, 'q'); sync(s); mouse(s, 90, 632); shot('army', s); wins[s].minimise()
    for n in range(3): run(12); [(draw(s), sync(s, 2), press(s, 'F5', 2, .08, .08), sync(s, 3), shot(f'fight-{n}', s), wins[s].minimise()) for s in 'hj']
    e = time.time() + 400
    while time.time() < e:
        run(20); c = clock('h'); say('clock', c); wins['h'].minimise()
        if c and c >= 150: break
    give_up('j', 'whole'); W(8); until('both results', lambda: all('The match is over' in log(x) for x in 'hj'), 90); ends('whole'); [journal(x, 'whole') for x in 'hj']
    for s in 'jh': draw(s); W(1); leave_program(s)
    keep('whole')
def secrets():
    "what is private in the logs and in the black window: names, addresses, the computer"
    words = ['Jürgen', 'Müller', 'Zoë', "O'Brien", 'Brien', lan(), socket.gethostname(), os.environ.get('USERNAME', '-'), os.environ.get('USER', '-'), ':\\Users', ':/Users']
    t = {f.name: f.read_text(encoding='utf-8', errors='replace') for f in [*(OUT / 'logs').glob('*'), *OUT.glob('console-*.txt')]}; say('TEXTS searched', len(t), 'bytes', sum(map(len, t.values())), sorted(t)[:40])
    for n, w in enumerate(words): hit = [k for k, x in t.items() if len(w) > 2 and re.search(re.escape(w), x, re.I)]; say('SECRET?', n, repr(w) if n < 5 or n > 8 else '(of this computer)', 'in', len(hit), hit[:4])
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC); threading.Thread(target=sample, daemon=True).start()
if 'vk' in SC and back.OS == 'win': loader(True); icd('lvp'); fake(True); ENV.update(h=CARD, j=CARD)      # software Vulkan draws twice as fast as Windows' own drawer
SCENES = dict(bat=bat_scene, places=places, f2=f2, killed=killed, f4=f4, f4old=f4old, whole=whole, secrets=secrets)
for name in SC:
    if name in SCENES:
        say('SCENE', name)
        try: SCENES[name]()
        except Exception:
            say('ERROR in', name, traceback.format_exc())
            for s in procs: shot('x-error', s)
if 'shell' in SC: shell(globals())
notes(); finish(0)
