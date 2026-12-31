"""windows-8: the package of 5230fbf96 as two friends would use it. w8.py PACKAGE OUT --scenes a,b"""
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
        shutil.rmtree(base(s), ignore_errors=True); conf(s).mkdir(parents=True); (base(s) / 'AppData/Local').mkdir(parents=True, exist_ok=True); text = dict(faction='standard_automaton', name=NAMES[s], page='host' if s == 'h' else 'join')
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
# ---- the driver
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
def facts(t): return [re.sub(r'\x1b\[[0-9;]*m', '', l)[:420] for l in t.splitlines() if re.search(r'AdapterInfo|panicked| ERROR | WARN |ssfake|Unable to find|Graphics:|cannot start|unwrap|Error|Instance::new|failed|called `|Media tier', l)]
def case(name, secs=45, **env):
    "one start of the game's own start screen; what is chosen, what is said, whether the screen comes"
    clear(); ROUND[0] = '-case'; shutil.rmtree(OUT / 'home-h-case', ignore_errors=True); s = 'h'; home = OUT / 'home-h-case'; home.mkdir()
    e = dict(os.environ, NO_COLOR='1', **env); e.update(APPDATA=str(home), LOCALAPPDATA=str(home / 'local')) if back.OS == 'win' else e.update(HOME=str(home))
    f = OUT / f'case-{name}.log'; b = time.time(); q = sp.Popen([str(a.package / ('space-scuffle.exe' if back.OS == 'win' else 'space-scuffle')), '--play'], cwd=a.package, env=e, stdin=sp.DEVNULL, stdout=open(f, 'wb'), stderr=sp.STDOUT)
    w = back.Win(q.pid); r = 'NO START SCREEN after %d s' % secs
    while time.time() < b + secs * max(1, a.slow):
        if q.poll() is not None: r = 'ENDED with code %d (0x%X)' % (q.returncode, q.returncode & 0xFFFFFFFF); break
        if w.find():
            back.focus(w); x = w.shot(); g = [g for g in golds(x) if g[2] > 90]
            if g: r = 'START SCREEN'; time.sleep(1); w.shot().save(OUT / f'case-{name}.png'); break
        time.sleep(.2)
    say('CASE', name, env, '->', r, 'after %.1f s' % (time.time() - b)); [say('   ', l) for l in facts(f.read_text(encoding='utf-8', errors='replace'))[:12]]; tidy(q); return r
def bat(name, secs=20, typed=False, **env):
    "as a player starts it: play.bat by a double click, with its black window; or typed into a command window after a `set`"
    if back.OS != 'win': return
    clear(); home = OUT / 'home-h-bat'; shutil.rmtree(home, ignore_errors=True); home.mkdir(); e = dict(os.environ, APPDATA=str(home), LOCALAPPDATA=str(home / 'local')); e.pop('RUST_BACKTRACE', None)
    c = 'cmd /k "' + ''.join(f'set {k}={v}&& ' for k, v in env.items() if k == 'WGPU_BACKEND') + 'play.bat"' if typed else 'cmd /c play.bat'; e.update({k: v for k, v in env.items() if not (typed and k == 'WGPU_BACKEND')})
    q = sp.Popen(c, cwd=a.package, env=e, creationflags=sp.CREATE_NEW_CONSOLE); time.sleep(secs); desktop(f'bat-{name}'); say('PLAY.BAT', name, c, 'the black window is', 'closed' if q.poll() is not None else 'open'); tidy(q)
def none_():
    "a Windows without the loader, then with it but without a driver, then with drivers that are broken"
    say('before anything: System32 holds', [x.name for x in SYS.glob('vulkan*')] if back.OS == 'win' else '-'); WHY = dict(RUST_LOG='info,wgpu_core=debug,wgpu_hal=debug')
    icd('none'); fake(False); loader(False); case('no-loader', **WHY); case('no-loader-vulkan', WGPU_BACKEND='vulkan'); bat('no-loader-vulkan', WGPU_BACKEND='vulkan')
    loader(True); case('no-driver', **WHY); case('no-driver-vulkan', WGPU_BACKEND='vulkan')
    for k in ('absent', 'nothing', 'garbage', 'nodll'): icd(k); case('icd-' + k, **WHY)
    icd('nothing'); case('icd-nothing-vulkan', WGPU_BACKEND='vulkan'); bat('icd-nothing')
def faces():
    "a driver that works, seen as it is and with other faces"
    loader(True); fake(False); icd('dzn'); case('dzn'); case('dzn-vulkan', WGPU_BACKEND='vulkan'); icd('lvp'); case('lvp'); case('lvp-vulkan', WGPU_BACKEND='vulkan'); case('lvp-typo', WGPU_BACKEND='directx')
    fake(True)
    for f in ('card', 'card,old10', 'card,old11', 'card,nodevice', 'card,crash'): case(f.replace(',', '-'), SSFAKE=f)
    for f in ('card,nodevice', 'card,crash'): n = f.replace('card,', ''); case(n + '-dx12', SSFAKE=f, WGPU_BACKEND='dx12'); bat(n, SSFAKE=f)
    bat('nodevice-dx12', typed=True, SSFAKE='card,nodevice', WGPU_BACKEND='dx12')
def start():
    "start-anyway: every kind of driver, without a word from the player"
    probe = lambda n, **e: (lambda b, r: say('PROBE', n, e, 'code 0x%X' % (r.returncode & 0xFFFFFFFF), 'after %.2f s' % (time.time() - b), r.stdout.strip().splitlines()))(time.time(), sp.run([str(a.package / 'space-scuffle.exe'), '--probe-graphics'], env=dict(os.environ, **e), capture_output=True, text=True, errors='replace', timeout=60))
    fake(False); icd('none'); loader(False)
    for n in range(3): probe(f'no-loader-{n}')
    case('sa-no-loader')
    loader(True); case('sa-no-driver'); icd('nothing'); case('sa-broken-entry'); icd('lvp'); case('sa-lvp-as-it-is'); fake(True)
    for n in range(3): probe(f'good-{n}', SSFAKE='card')
    for n in range(3): case(f'sa-good-{n}', SSFAKE='card'); case(f'sa-good-not-asked-{n}', SSFAKE='card', WGPU_BACKEND='vulkan')
    for f in ('nodevice', 'crash', 'hang'): case('sa-' + f, SSFAKE='card,' + f); bat('sa-' + f, 40, SSFAKE='card,' + f)
    case('sa-hand-dx12', SSFAKE='card,nodevice', WGPU_BACKEND='dx12'); case('sa-hand-vulkan', SSFAKE='card,nodevice', WGPU_BACKEND='vulkan'); bat('sa-hand-vulkan', SSFAKE='card,nodevice', WGPU_BACKEND='vulkan')
    shutil.copy(VK / 'empty.dll', a.package / 'd3d12.dll')
    try:
        for f in ('nodevice', 'crash'): case('sa-nothing-' + f, SSFAKE='card,' + f); bat('sa-nothing-' + f, SSFAKE='card,' + f)
    finally: (a.package / 'd3d12.dll').unlink()
def ps(c): r = sp.run(['pwsh', '-NoProfile', '-Command', c], capture_output=True, text=True, errors='replace', timeout=60); say('PS ->', re.sub(r'\s+', ' ', r.stdout + r.stderr)[-500:])
def dumptest():
    "a program that dies must leave a dump, or 'no dump' would say nothing"
    loader(True); icd('lvp'); fake(True); case('dumptest', SSFAKE='card,crash'); time.sleep(6); say('DUMPS after a crash made on purpose:', [x.name for x in (OUT / 'dumps').glob('*')]); [x.unlink() for x in (OUT / 'dumps').glob('*')]
CARD = dict(SSFAKE='card'); DX = dict(WGPU_BACKEND='dx12') if back.OS == 'win' else dict(SSFAKE='card')
# ---- the same battle on both
def files():
    "the battle of this test: a siege line with two storm casters against raiders; the storm needs no research here"
    r = Path(os.environ.get('SPACE_SCUFFLE_ASSETS', a.package / 'assets')); f = r / 'catalog/start_loadouts.ron'; t = f.read_text(encoding='utf-8')
    if 'w7_line' not in t:
        k = t.index('loadouts: [') + 11
        f.write_text(t[:k] + '\n(slug: "w7_line", display_name: "Test line", town_hall: "foundry_core_dome", units: [(slug: "railgun_crawler", count: 3), (slug: "cerebral_elder", count: 2), (slug: "pulse_bot", count: 6)]),' + t[k:], encoding='utf-8', newline='\n')
        u = r / 'catalog/upgrades.ron'; x = u.read_text(encoding='utf-8'); m = re.search(r'UnlockAbility\(\s*target_slug: "cerebral_elder",\s*ability_slug: "Psionic Storm",\s*\),', x); u.write_text(x[:m.start()] + x[m.end():], encoding='utf-8', newline='\n')
        v = r / 'catalog/units.ron'; x = v.read_text(encoding='utf-8'); i = x.index('slug: "cerebral_elder"'); x = x[:i] + x[i:].replace('start_energy: 50.0', 'start_energy: 200.0', 1); v.write_text(x, encoding='utf-8', newline='\n')
        s = (r / 'scenarios/showcase_effects.ron').read_text(encoding='utf-8').replace('showcase_siege_line', 'w7_line'); (r / 'scenarios/w7.ron').write_text(s, encoding='utf-8', newline='\n')
def solo(tag, env, scenario='scenarios/w7.ron'):
    clear(); ROUND[0] = '-' + tag; ENV['h'] = env; runs['h'] += 0; b = time.time(); client('h', mode=('--skirmish', '--scenario', scenario)); z = None
    while time.time() < b + 300 * max(1, a.slow):
        if procs['h'].poll() is not None: say('GONE while loading', procs['h'].returncode); return None
        z = ocr.read(wins['h'].shot())
        if z['ok']: break
        time.sleep(.2)
    say('FIRST LOAD', tag, 'the match stands on the screen %.1f s after the start (my waits of about 5 s in it), clock' % (time.time() - b), z and z['t']); [say('   ', l) for l in facts(log('h'))]; return z['ok']
def battle(tag, env, until_=30, wall=480):
    "a picture at each new second of the match's clock; the same keys at the same clock"
    if not solo(tag, env): return
    w = wins['h']; s = 'h'; b = time.time(); last = -1; plan = list(PLAN); w.move(640, 300); first = None
    while time.time() < b + wall:
        im = w.shot(); z = ocr.read(im)
        if z['ok'] and z['t'] != last:
            last = z['t']; im.save(OUT / f'{tag}-c{last:03}.png'); first = first or (last, time.time())
            if last >= until_: break
        while plan and last >= plan[0][0]: _, f = plan.pop(0); f(); say('did at', last)
        if procs[s].poll() is not None: say('GONE in battle', procs[s].returncode); return
        time.sleep(.1)
    say('BATTLE', tag, 'clock', first and first[0], '->', last, 'in %.0f s' % (time.time() - (first or (0, b))[1])); mark['h'] = 0; [say('   ', l) for l in facts(log('h'))]
def tap(*k): [press('h', x, h=.25, g=.35) for x in k]
def at(x, y, b=1): mouse('h', x, y, b)
def order(k, x, y): press('h', k, h=.4); sync('h', 2); at(x, y)
PLAN = [(3, lambda: at(392, 322)), (6, lambda: at(345, 320)), (8, lambda: order('e', 640, 300)), (13, lambda: order('e', 690, 313))]
def fights():
    files(); shaders(); loader(True); icd('lvp'); fake(True); battle('dx', DX); battle('vk', CARD)
# ---- the window
def alive(what, secs=6):
    w = wins['h']; sync('h', 2); time.sleep(secs / 3)
    if procs['h'].poll() is not None: say('WINDOW', what, 'THE GAME IS GONE, code 0x%X' % (procs['h'].returncode & 0xFFFFFFFF)); return False
    if w.iconic(): say('WINDOW', what, 'minimised'); return True
    x = w.shot(); d = np.asarray(x.convert('RGB')).astype(int); nshot[0] += 1; n = f'{nshot[0]:02}-win-{what}'; x.save(OUT / f'{n}.png')
    e = d[-40:].max(), d[:, -40:].max(); say('WINDOW', n, w.size(), 'at', w.org(), 'mean %.0f, brightest at the lower and right edge %d %d' % (d.mean(), *e)); return True
def title(which):
    "a click on a button of the window's title bar"
    r = back.wt.RECT(); u = back.u; u.GetWindowRect(back.wt.HWND(wins['h'].h), back.ctypes.byref(r)); z = u.IsZoomed(back.wt.HWND(wins['h'].h)); x = r.right - (8 if z else 8) - {'close': 23, 'max': 69, 'min': 115}[which]; y = r.top + (20 if z else 14)
    back.focus(wins['h']); u.SetCursorPos(x, y); time.sleep(1); wins['h'].button(1, 1); time.sleep(.15); wins['h'].button(1, 0); time.sleep(1.5); say('title bar', which, 'zoomed', u.IsZoomed(back.wt.HWND(wins['h'].h)), 'minimised', wins['h'].iconic())
def alttab():
    u = back.u; v = lambda k, d: u.keybd_event(k, u.MapVirtualKeyW(k, 0), 0 if d else 2, 0); v(0x12, 1); time.sleep(.3); v(9, 1); time.sleep(.1); v(9, 0); time.sleep(.5); v(0x12, 0); time.sleep(1.5); say('Alt+Tab; the game is in front:', wins['h'].active())
def moves(tag):
    w = wins['h']; ok = lambda what: alive(f'{tag}-{what}')
    if not ok('first'): return
    for x, y in ((1000, 600), (1600, 900), (801, 451), (320, 240), (1280, 720)):
        w.resize(x, y)
        if not ok(f'resize-{x}x{y}'): return
    for n in range(12): w.resize(700 + 70 * n, 500 + 30 * n); time.sleep(.05)
    if not ok('dragged'): return
    w.resize(1280, 720)
    if back.OS != 'win': w.minimise(); time.sleep(2); w.raise_(); return ok('restored')
    for n in range(2):
        title('max')
        if not ok(f'button-full-{n}'): return
        title('max')
        if not ok(f'button-back-{n}'): return
    title('min'); time.sleep(8); say('minimised', w.iconic()); back.focus(w)
    if not ok('restored'): return
    title('max'); title('min'); time.sleep(4); back.focus(w)
    if not ok('full-minimised-restored'): return
    title('max'); w.place(0, 0); note = sp.Popen(['notepad.exe']); time.sleep(4); say('Notepad beside; the game is in front:', w.active()); desktop(f'd-{tag}-beside')
    for n in range(3):
        alttab()
        if not ok(f'alttab-{n}'): return
    note.kill(); sp.run(['taskkill', '/F', '/IM', 'notepad.exe'], capture_output=True); back.focus(w); ok('end'); return True
def windows():
    files(); loader(True); icd('lvp'); fake(True)
    for tag, env in (('vk', CARD), ('dx', DX)):
        clear(); ROUND[0] = '-w' + tag; ENV['h'] = env; client('h'); W(3); say('-- start screen', tag); moves(tag + '-start'); [say('   ', l) for l in facts(log('h'))]
        if solo('m' + tag, env): moves(tag + '-match'); [say('   ', l) for l in facts(log('h'))]
        if tag == 'vk' and procs['h'].poll() is None and back.OS == 'win': title('close'); time.sleep(8); say('closed by its X: code', procs['h'].poll())
def validation():
    "the Khronos validation layer watches the start screen, the battle and a few resizes"
    files(); loader(True); icd('lvp'); fake(False); v = dict(WGPU_BACKEND='vulkan', WGPU_VALIDATION='1', WGPU_DEBUG='1', RUST_LOG='info,wgpu_hal=warn,wgpu_core=warn')
    values('ExplicitLayers', *([os.environ['VALIDATION']] if os.environ.get('VALIDATION') else [])); shaders(); battle('val', v, 30, 300)
    if procs.get('h') and procs['h'].poll() is None: moves('val-match')
    t = log('h'); L = re.findall(r'(VUID[\w-]+|SYNC-[\w-]+|UNASSIGNED[\w-]+)', t); say('VALIDATION messages', {k: L.count(k) for k in sorted(set(L))}, 'lines of wgpu_hal', len(re.findall('wgpu_hal', t)))
def layers():
    import psutil
    try: say('LIBRARIES', sorted({Path(m.path).name for m in psutil.Process(procs['h'].pid).memory_maps() if re.search('vk|vulkan|valid|ssfake|d3d12|d3d10warp', Path(m.path).name, re.I)}))
    except Exception as x: say('no list of libraries', repr(x))
def valcheck():
    "is the validation layer really there? then the same with its best-practice advice on, which must say something"
    files(); loader(True); icd('lvp'); fake(False); v = dict(WGPU_BACKEND='vulkan', WGPU_VALIDATION='1', WGPU_DEBUG='1', RUST_LOG='info,wgpu_hal=info,wgpu_core=warn')
    values('ExplicitLayers', *([os.environ['VALIDATION']] if os.environ.get('VALIDATION') else [])); f = a.package / 'vk_layer_settings.txt'
    for n, t in (('valplain', None), ('valbest', 'khronos_validation.validate_best_practices = true\nkhronos_validation.report_flags = error,warn,perf,info\n')):
        if t: f.write_text(t)
        solo(n, v); layers(); time.sleep(40); t = log('h'); L = re.findall(r'(VUID[\w-]+|SYNC-[\w-]+|UNASSIGNED[\w-]+|BestPractices[\w-]+)', t); say('VALIDATION', n, {k: L.count(k) for k in sorted(set(L))}, [l[:300] for l in t.splitlines() if 'wgpu_hal' in l][:6])
    f.unlink(); values('ExplicitLayers')
# ---- one on Vulkan against one on Direct3D 12
MINE = dict(h=(474, 211), j=(646, 392)); HOSTAT = ('--net-host-address', f'127.0.0.1:{a.port}')
def mixed():
    "both start with a small army; each side attacks; three minutes; Ben gives up"
    clear(); time.sleep(2); loader(True); icd('lvp'); fake(True); ROUND[0] = '-mixed'; ENV['h'] = CARD; ENV['j'] = DX
    f = Path(os.environ.get('SPACE_SCUFFLE_ASSETS', a.package / 'assets')) / 'catalog/start_loadouts.ron'; t = f.read_text(encoding='utf-8'); i = t.index('slug: "standard_automaton"'); k = t.index('units: [', i) + 8
    if '/*w7*/' not in t: f.write_text(t[:k] + '/*w7*/\n (slug: "pulse_bot", count: 8), (slug: "rhino_beetle", count: 2), (slug: "railgun_crawler", count: 2),' + t[k:], encoding='utf-8', newline='\n')
    for n in range(3):
        clear(); time.sleep(2); ROUND[0] = f'-mixed{n}'; client('h', extra=HOSTAT); client('j', f'127.0.0.1:{a.port}'); shot('setup'); [say('   ', s, l) for s in 'hj' for l in facts(log(s))]
        step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(1); draw('j'); step('j', *GO, lambda: not gold_at('j', *GO), 'Join'); t0 = accept()
        if until('both worlds', lambda: all('Orders take' in log(s) and clock(s) is not None for s in 'hj'), 320): break
        desktop(f'd-stuck-{n}'); shot('x-no-world')
    else: return
    say('both show the map %.1f s after Accept' % (time.time() - t0)); shot('world')
    for s in 'hj': workers(s, MINE[s])
    for s in 'hj': wins['j' if s == 'h' else 'h'].minimise(); draw(s); sync(s, 3); press(s, 'F5'); sync(s); press(s, 'q'); sync(s); mouse(s, 90, 632); shot('army', s); wins[s].minimise()
    for n in range(4): run(9); [(draw(s), sync(s, 2), press(s, 'F5', 2, .08, .08), sync(s, 3), shot(f'fight-{n}', s), wins[s].minimise()) for s in 'hj']
    e = time.time() + 600
    while time.time() < e:
        run(30); c = clock('h'); say('clock', c); wins['h'].minimise()
        if c and c >= 185: break
    shot('minute3'); say('clocks', ' '.join(f'{s} {clock(s)}' for s in 'hj')); mark.update({s: len(log(s)) for s in 'hj'}); surrender(); W(8); [look(s, 'end') for s in 'jh']
    until('records', lambda: all('recorded in' in log(s) for s in 'hj'), 60, gone=False); to_setup(); W(3); shot('setup-again'); say('records', [str(x.name) + ' %d' % x.stat().st_size for x in OUT.glob('rec-*/*')])
import traceback
if back.OS == 'win':
    import winreg as r_
    k_ = r_.CreateKeyEx(r_.HKEY_LOCAL_MACHINE, r'SOFTWARE\Microsoft\Windows\Windows Error Reporting\LocalDumps', 0, r_.KEY_ALL_ACCESS | r_.KEY_WOW64_64KEY); r_.SetValueEx(k_, 'DumpFolder', 0, r_.REG_EXPAND_SZ, str(OUT / 'dumps')); r_.SetValueEx(k_, 'DumpType', 0, r_.REG_DWORD, 1); (OUT / 'dumps').mkdir(exist_ok=True)
    ps("$k='HKLM:\\SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting'; Get-ItemProperty $k | Select Disabled,DontShowUI | Out-String; Set-ItemProperty $k Disabled 0; Remove-ItemProperty 'HKCU:\\SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting' Disabled -ErrorAction SilentlyContinue; Set-Service WerSvc -StartupType Manual; Start-Service WerSvc; (Get-Service WerSvc).Status")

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
def list_open(w): x = np.asarray(w.shot().convert('RGB')).astype(int)[588:614, 215:305]; return (x[..., 0] - x[..., 2]).mean() > 25      # the button itself turns golden
def consoles():
    if back.OS != 'win': return set()
    c = back.ctypes; out = set()
    @c.WINFUNCTYPE(back.wt.BOOL, back.wt.HWND, back.wt.LPARAM)
    def each(h, _):
        b = c.create_unicode_buffer(80); back.u.GetClassNameW(back.wt.HWND(h), b, 80)
        if b.value in ('CASCADIA_HOSTING_WINDOW_CLASS', 'ConsoleWindowClass') and back.u.IsWindowVisible(h): out.add(h)
        return True
    back.u.EnumWindows(each, 0); return out
def ends_of_program():
    "every way a program ends, started by play.bat as by a double click; what the log and the black window say"
    import psutil
    for n, way in enumerate(('exit', 'x', 'console', 'killed', 'crash', 'nogpu')):
        clear(); s = 'h'
        if n == 0: shutil.rmtree(base(s), ignore_errors=True)
        base(s).mkdir(parents=True, exist_ok=True); e = envof(s); e.pop('RUST_BACKTRACE', None)
        if way == 'nogpu': e['WGPU_BACKEND'] = 'directx'
        old_ = consoles(); q = sp.Popen('cmd /c play.bat' if back.OS == 'win' else [str(a.package / 'space-scuffle'), '--play'], cwd=a.package, env=e, **(dict(creationflags=sp.CREATE_NEW_CONSOLE) if back.OS == 'win' else {}))
        def game():
            for p in ([psutil.Process(q.pid)] + psutil.Process(q.pid).children(recursive=True)) if q.poll() is None else []:
                try:
                    if p.name().startswith('space-scuffle') or p.name() == 'client': return p
                except psutil.Error: pass
        if way == 'nogpu': time.sleep(12); desktop('prog-nogpu'); say('WAY', way, 'black window', 'closed' if q.poll() is not None else 'open'); tidy(q); tailof(s, 6); continue
        def there():
            p = game()
            if not p: return
            w = back.Win(p.pid); return (w, p) if w.find() else None
        r = until('the window', there, 60)
        if not r: desktop(f'prog-{way}-none'); tidy(q); continue
        w, p = r; wins[s] = w; procs[s] = q; until('the start screen', lambda: back.focus(w) is not None and gold_at(s, *GO), 60); W(2)
        if way == 'exit':
            step(s, 261, 601, lambda: list_open(w), 'Controls', wait=5); W(1); shot('controls', s); say('CONTROLS page; files', [x.name for x in logs(s)]); click(s, 261, 601); W(1); click(s, 144, 601)
        elif way == 'x': xbutton(s)
        elif way == 'console': c = consoles() - old_; say('closing the black window', len(c)); [back.u.PostMessageW(back.wt.HWND(h), 0x10, 0, 0) for h in c]
        elif way == 'killed': p.kill()
        else: crash(p.pid)
        try: p.wait(20)
        except psutil.TimeoutExpired: say('STILL RUNS', way)
        time.sleep(4); desktop(f'prog-{way}'); say('WAY', way, 'black window', 'closed, code %s' % q.returncode if q.poll() is not None else 'open'); tidy(q); tailof(s, 5)
    procs.clear(); keep('prog', 'h')
def files_():
    "what a player finds in the folder; the start file alone, as from inside the zip"
    say('FOLDER', sorted(x.name for x in a.package.iterdir())); [shutil.copy(a.package / n, OUT / n) for n in ('README.txt', 'play.bat') if (a.package / n).exists()]
    if back.OS == 'win':
        d = OUT / 'alone'; d.mkdir(); shutil.copy(a.package / 'play.bat', d); q = sp.Popen('cmd /c play.bat', cwd=d, creationflags=sp.CREATE_NEW_CONSOLE); time.sleep(4); desktop('bat-from-zip'); tidy(q)
class Twin:
    "a router that sends each datagram of the guest from two ports in any order; with `change`, only from the second one once the host has said yes"
    def __init__(s, port, host, change):
        s.host, s.change, s.yes, s.guest, s.stop = host, change, False, None, False; s.a = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.a.bind(('127.0.0.1', port))
        s.up = [socket.socket(socket.AF_INET, socket.SOCK_DGRAM) for _ in 'ab']; [k.bind(('127.0.0.1', 0)) for k in s.up]
        for k in (s.a, *s.up):
            if hasattr(socket, 'SIO_UDP_CONNRESET'): k.ioctl(socket.SIO_UDP_CONNRESET, False)
        threading.Thread(target=s.inn, daemon=True).start(); [threading.Thread(target=s.out, args=(i,), daemon=True).start() for i in (0, 1)]
    def send(s, i, d):
        try: s.up[i].sendto(d, s.host)
        except OSError: pass
    def inn(s):
        while not s.stop:
            try: d, s.guest = s.a.recvfrom(2048)
            except OSError: time.sleep(.01); continue
            for i in (0, 1):
                if s.change == 'deaf': threading.Timer(.1 * i, s.send, (i, d)).start(); continue      # the copy without an answer comes first
                if i == 0 and s.change and s.yes: continue
                if i == 1 and s.change and not s.yes: continue
                threading.Timer(random.uniform(0, .15), s.send, (i, d)).start()
    def out(s, i):
        while not s.stop:
            try: d, _ = s.up[i].recvfrom(2048)
            except OSError: time.sleep(.01); continue
            if i == 0 and s.change and s.yes: continue
            if s.guest:
                try: s.a.sendto(d, s.guest)
                except OSError: pass
    def close(s): s.stop = True; [k.close() for k in (s.a, *s.up)]
def linked(s): return 'Orders take' in log(s)
def lan():
    k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.connect(('192.0.2.1', 9)); ip = k.getsockname()[0]; k.close(); return ip
def host_up(): step('h', *GO, lambda: not gold_at('h', *GO), 'Host'); W(.5)
def join_up(): draw('j'); step('j', *GO, lambda: not gold_at('j', *GO), 'Join')
def join_once(kind, n):
    "both programs new; Host, Join, Accept; both must have the link; then both are ended"
    new(); road_ = None; at = dict(direct='127.0.0.1', lan=lan(), name=socket.gethostname()).get(kind, '127.0.0.1') + f':{a.port}'
    if kind in ('twoports', 'newport', 'deaf'): road_ = Twin(a.port + 1, ('127.0.0.1', a.port), dict(newport=True, deaf='deaf').get(kind, False)); at = f'127.0.0.1:{a.port + 1}'
    try:
        client('h'); client('j', at); host_up()
        if n == 0: shot(f'join-{kind}-hosting', 'h')
        join_up(); g = until('the question', t_asked, 25)
        if not g: say('JOIN', kind, n, 'NOT ASKED'); shot(f'join-{kind}-{n}-x'); return False
        if n == 0: shot(f'join-{kind}-question')
        if road_: road_.yes = True
        t = time.time(); step('h', g[0][0], g[0][1], lambda: linked('h') or not t_asked(), 'Accept', wait=4)
        ok = until('the link', lambda: linked('h') and linked('j'), 25); say('JOIN', kind, n, 'LINKED after %.1f s' % (time.time() - t) if ok else 'FAILED h %s j %s' % (linked('h'), linked('j')))
        if not ok: shot(f'join-{kind}-{n}-x'); keep(f'join-{kind}-{n}')
        return bool(ok)
    finally:
        if road_: road_.close()
def t_asked(): return [x for x in golds(wins['h'].shot()) if 250 < x[1] < 530 and x[0] < 940 and not gold_at('h', *GO)] if back.focus(wins['h']) is not None else None
def control():
    "the same road with the package before the repair, then with this one: does my road show the fault at all?"
    new_ = a.package
    try: a.package = Path(os.environ['OLD']); say('OLD PACKAGE', a.package.name); joins(('deaf', 'twoports'))
    finally: clear(); a.package = new_
    say('THIS PACKAGE', a.package.name); joins(('deaf',))
def joins(kinds=('direct', 'lan', 'name', 'twoports', 'newport')):
    got = {}
    for kind in kinds:
        for n in range(a.rounds):
            try: r = join_once(kind, n)
            except Exception as x: say('JOIN', kind, n, 'MY SCRIPT', repr(x)); r = None
            got.setdefault(kind, []).append(r)
    clear(); say('JOINS', got)
def type_join(t, tag, to=40):
    "types it, Enter; the words that follow, and when"
    draw('j'); fill('j', 640, 333, t); q = time.time(); press('j', 'Return'); W(1.5); shot('wrong-' + tag + '-early', 'j')
    r = until('an answer', lambda: 'asked' if t_asked() else 'setup' if back.focus(wins['j']) is not None and gold_at('j', *GO) else None, to); say('TYPED', t, '->', r, '%.1f s after Enter' % (time.time() - q)); shot('wrong-' + tag, 'j')
    if r == 'asked': g = t_asked(); g and step('h', g[0][0] - 176, g[0][1], lambda: not t_asked(), 'Decline'); until('setup of j', lambda: back.focus(wins['j']) is not None and gold_at('j', *GO), 20); shot('wrong-' + tag + '-declined', 'j')
def wrong():
    "wrong addresses while nobody hosts; then a host that comes late; then right ones of other kinds"
    new(); client('h'); client('j', '127.0.0.1')
    for t, tag in (('192.0.2.99', 'deaf'), (f'127.0.0.1:{a.port}', 'nobody'), ('hello there', 'words'), ('http://192.0.2.99', 'http'), ('192.0.2', 'short'), ('no-such-pc', 'noname')): type_join(t, tag)
    draw('j'); fill('j', 640, 333, f'127.0.0.1:{a.port}'); press('j', 'Return'); q = time.time(); time.sleep(7); host_up(); g = until('the question to a late host', t_asked, 20); say('LATE HOST', 'asked %.1f s after Enter' % (time.time() - q) if g else 'NOT ASKED'); shot('late-host')
    if g: step('h', g[0][0] - 176, g[0][1], lambda: not t_asked(), 'Decline'); W(3); shot('late-declined', 'j')
    for t, tag in ((f'[::1]:{a.port}', 'v6'), (lan(), 'noport')): type_join(t, tag)
    keep('wrong'); [tailof(s, 8) for s in 'hj']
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
    say('MATCH', tag, 'both worlds %.0f s after Accept' % (time.time() - t0)); time.sleep(8)
    for s in 'hj' if work else '': workers(s, MINE[s]); hide(s)
    run(10)
ROAD = None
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
def e_surrender(): match('surrender'); run(20); give_up('j', 'surrender'); ends('surrender'); [leave_program(s) for s in 'hj']; tailof('h', 2); keep('surrender')
def leave_program(s): xbutton(s); gone(s)
def e_leave(): match('leave', work=False); leave_match('j', 'leave'); W(3); ends('leave')
def e_window(): match('window', work=False); draw('j'); W(1); xbutton('j'); gone('j'); W(6); ends('window', 'h')
def offered(s='j'): return next((g for g in golds(wins[s].shot()) if g[2] > 200 and g[1] < 560 and g[0] < 1000), None)
def way_back(s, tag, press_=True):
    hide('j' if s == 'h' else 'h'); client(s, keep=True); g = until('the offer', lambda: back.focus(wins[s]) is not None and offered(s), 60); W(1); shot(f'{tag}-offer', s)
    if g and press_: step(s, g[0], g[1], lambda: not offered(s), 'Back into the match')
    return g
def e_cut():
    "cut for 40 s, mended, cut again; Ada leaves after 25 s; mended: what does Ben read?"
    match('cut'); ROAD.go(None); t = time.time(); say('CUT'); [(time.sleep(max(0, t + x - time.time())), shot(f'cut-{x}')) for x in (6, 36)]; ROAD.go('127.0.0.1'); say('MENDED'); W(4); shot('cut-mended'); run(20); shot('cut-goes-on'); pass
    run(5); ROAD.go(None); say('CUT AGAIN'); time.sleep(25); leave_match('h', 'cut'); ROAD.go('127.0.0.1'); say('MENDED'); time.sleep(12); ends('cut')
def e_crash(s='j', tag='crash'):
    "one game crashes in the match, comes back, they play on, the host surrenders"
    o = 'h' if s == 'j' else 'j'; match(tag); run(15); crash(procs[s].pid); gone(s); tailof(s, 4); procs.pop(s); draw(o); W(8); shot(tag + '-waits', o); way_back(s, tag)
    r = until('plays again', lambda: 'back in its match' in log(s), 200); say('BACK' if r else 'NOT BACK'); W(3); shot(tag + '-back'); run(20); pass; give_up('h', tag); ends(tag, 'hj'); [leave_program(x) for x in 'hj']; keep(tag)      # a normal end writes the record
def e_hostcrash(): e_crash('h', 'hostcrash')
def e_gone():
    "Ben's game is killed; Ada leaves the interrupted match; Ben comes back"
    match('gone', work=False); procs['j'].kill(); gone('j'); procs.pop('j'); draw('h'); time.sleep(25); shot('gone-waits', 'h'); leave_match('h', 'gone'); W(2); way_back('j', 'gone'); time.sleep(20); shot('gone-told'); ends('gone')
def e_defeat():
    "Ben's workers destroy his own hall, which this scene has made weak in the unpacked files"
    r = Path(os.environ.get('SPACE_SCUFFLE_ASSETS', a.package / 'assets')); f = r / 'catalog/structures.ron'; t = f.read_text(encoding='utf-8'); i = t.index('slug: "foundry_core_dome"')
    f.write_text(t[:i] + t[i:].replace('max_hp: 1500.0', 'max_hp: 60.0', 1), encoding='utf-8', newline='\n')
    try:
        match('defeat'); draw('j'); wins['j'].move(640, 640); sync('j'); [(press('j', k), sync('j')) for k in '1q']; mouse('j', 634, 260); shot('defeat-order', 'j')
        run(12); draw('j'); W(2); r_ = until('a result', lambda: any(250 < g[1] < 560 and g[2] > 150 for g in golds(wins['j'].shot())), 60); say('RESULT' if r_ else 'NO RESULT'); ends('defeat')
        for s in 'jh': draw(s); W(1); g = [g for g in golds(wins[s].shot()) if 250 < g[1] < 560 and g[2] > 150]; g and click(s, g[0][0], g[0][1]); W(3); shot('again', s)
        W(8); shot('again-both')
    finally: f.write_text(t, encoding='utf-8', newline='\n')
def secrets():
    "what is private in the logs: names, addresses, the computer, tickets"
    ip = lan(); words = [*USERS.values(), 'Jürgen', 'Zoë', *NAMES.values(), ip, socket.gethostname(), os.environ.get('USERNAME', '-'), os.environ.get('USER', '-'), '192.0.2.99', 'no-such-pc', 'hello there', '::1']
    t = {f.name: f.read_text(encoding='utf-8', errors='replace') for f in (OUT / 'logs').glob('*')}; say('LOGS kept', len(t), 'bytes', sum(map(len, t.values())))
    for w in dict.fromkeys(words): n = [k for k, x in t.items() if re.search(r'(?<![\w])' + re.escape(w) + r'(?![\w])', x, re.I)]; say('SECRET?', len(w), 'letters', repr(w) if w in (*USERS.values(), *NAMES.values()) else '(of the runner or typed) ' + w[:4], 'in', len(n), n[:3])
    hexes = {h for x in t.values() for h in re.findall(r'\b[0-9a-f]{16,}\b', x)}; say('LONG NUMBERS', list(hexes)[:10]); say('ADDRESSES', sorted({x for y in t.values() for x in re.findall(r'\b\d+\.\d+\.[\d.…]+(?::\d+)?', y)})[:40])
say(back.OS, 'screen', back.screen(), 'cores', os.cpu_count(), 'scenes', SC); threading.Thread(target=sample, daemon=True).start()
if back.OS == 'win' and 'start' in SC: loader(True); icd('none')
if 'vk' in SC and back.OS == 'win': loader(True); icd('lvp'); fake(True); ENV.update(h=CARD, j=CARD)      # software Vulkan draws twice as fast as Windows' own drawer
SCENES = dict(files=files_, start=start, programs=ends_of_program, joins=joins, wrong=wrong, surrender=e_surrender, leave=e_leave, window=e_window, cut=e_cut, crash=e_crash, gone=e_gone, hostcrash=e_hostcrash, control=control, defeat=e_defeat, secrets=secrets)
for name in SC:
    if name in SCENES:
        say('SCENE', name)
        try: SCENES[name]()
        except Exception:
            say('ERROR in', name, traceback.format_exc())
            for s in procs: shot('x-error', s)
if 'shell' in SC: shell(globals())
notes(); finish(0)
