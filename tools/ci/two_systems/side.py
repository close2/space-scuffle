"""One player's computer: starts the game there, moves its mouse and keys, takes its pictures, reads its files.
Used directly on Windows, and as a program inside the Linux beside it, which is asked over its stdin and stdout."""
import base64, io, os, pickle, shutil, signal, subprocess as sp, sys, time
from pathlib import Path
import back
WIN = back.OS == 'win'
class Side:
    def __init__(s, package, home, out):
        s.package = Path(package); s.home = Path(home); s.out = Path(out); s.out.mkdir(parents=True, exist_ok=True); s.q = None; s.w = None; s.n = 0; s.seen = {}
        s.exe = s.package / ('space-scuffle.exe' if WIN else 'space-scuffle')
    def about(s):
        import platform; r = sp.run([str(s.exe), '--content-identity'], capture_output=True, cwd=s.package, env=s.env()); return f'{platform.system()} {platform.release()}, {os.cpu_count()} cores, screen {back.screen()}', r.stdout.decode().replace('\r', ''), r.stderr.decode()[-300:]
    def env(s):
        e = dict(os.environ, NO_COLOR='1', RUST_BACKTRACE='1')
        if s.exe.is_symlink(): e['SPACE_SCUFFLE_ASSETS'] = str(s.package / 'assets')      # the rehearsal
        if WIN: e.update(USERPROFILE=str(s.home), USERNAME=s.home.name, APPDATA=str(s.home / 'AppData/Roaming'), LOCALAPPDATA=str(s.home / 'AppData/Local'))
        else: e.update(HOME=str(s.home)); [e.pop(k) for k in list(e) if k == 'WAYLAND_DISPLAY' or k.startswith('XDG_') and k != 'XDG_RUNTIME_DIR']
        return e
    def data(s): return [s.home / 'AppData/Roaming', s.home / 'AppData/Local'] if WIN else [s.home / '.config', s.home / '.local', s.home / '.cache']
    def conf(s): return s.data()[0] / 'space-scuffle'
    def fresh(s, settings):
        for d in s.data(): shutil.rmtree(d, ignore_errors=True); d.mkdir(parents=True)
        s.conf().mkdir(); (s.conf() / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in settings.items()) + '}', encoding='utf-8')
    def start(s):
        s.n += 1; s.console = s.out / f'console-{s.n}.log'
        s.q = sp.Popen([str(s.exe), '--play', '--net-record', str(s.out / 'records')], cwd=s.package, env=s.env(), stdin=sp.DEVNULL, stdout=open(s.console, 'wb'), stderr=sp.STDOUT); s.w = back.Win(s.q.pid)
    def text(s): return s.console.read_text(encoding='utf-8', errors='replace') if s.n else ''
    def ready(s): return 'Settings are kept' in s.text() and bool(s.w.find())
    def place(s): s.w.place(0, 0)
    def poll(s): return s.q.poll() if s.q else 'none'
    def kill(s):
        if s.q and s.q.poll() is None: s.q.kill()
        return s.q.wait(20) if s.q else None
    def wait(s, to):
        try: return s.q.wait(to)
        except sp.TimeoutExpired: return 'still runs'
    def show(s): return back.focus(s.w)
    def hide(s): s.w.minimise() if s.poll() is None else None
    def shot(s): b = io.BytesIO(); s.w.shot().convert('RGB').save(b, 'png', compress_level=1); return b.getvalue()
    def whole(s):
        if not WIN: return None
        b = io.BytesIO(); back.ImageGrab.grab(all_screens=True).save(b, 'png'); return b.getvalue()
    def click(s, x, y, b=1, slow=.3): s.show(); w = s.w; w.move(640, 300); time.sleep(slow); w.move(x, y); time.sleep(slow); w.button(b, 1); time.sleep(.12); w.button(b, 0); time.sleep(slow)
    def move(s, x, y): s.w.move(x, y)
    def key(s, k, m=None, h=.3):
        if m: s.w.key(m, 1); time.sleep(h)
        s.w.key(k, 1); time.sleep(h); s.w.key(k, 0); time.sleep(h)
        if m: s.w.key(m, 0); time.sleep(h)
    def close(s):
        s.show()
        if not WIN: sp.run(['xdotool', 'key', 'alt+F4']); return
        r = back.wt.RECT(); back.u.GetWindowRect(back.wt.HWND(s.w.h), back.ctypes.byref(r)); back.u.SetCursorPos(r.right - 31, r.top + 14); time.sleep(.8); s.w.button(1, 1); time.sleep(.15); s.w.button(1, 0)
    def logs(s): return {f.name: f.read_text(encoding='utf-8', errors='replace') for f in sorted(s.conf().glob('log-*.txt'))}
    def files(s, extra=()):
        "records, the files about games that differ, consoles and logs, as bytes"
        r = {str(f.relative_to(s.out)).replace('\\', '/'): f.read_bytes() for f in s.out.rglob('*') if f.is_file()}
        for d in s.data(): r.update({f.name: f.read_bytes() for f in d.rglob('*') if f.is_file() and (f.suffix == '.sslog' or f.name.startswith('log-'))})
        return r
    def edit(s, name, old=None, new=None):
        "changes a file of the unpacked game; without `new` puts it back"
        f = s.package / 'assets' / name; k = s.seen.setdefault(name, f.read_bytes())
        if new is None: f.write_bytes(k); return
        t = k.decode('utf-8').replace('\r\n', '\n')
        for o, n in zip(old, new):
            i = t.index(o); j = t.index('units: [', i) + 8; t = t[:j] + n + t[j:]
        f.write_bytes(t.encode('utf-8'))
    def load(s):
        try: import psutil
        except ImportError: return None
        r = [round(psutil.cpu_percent()), psutil.virtual_memory().available >> 20]
        try: p = s.seen.setdefault(('p', s.q.pid), psutil.Process(s.q.pid)); r += [round(p.cpu_percent()), p.memory_info().rss >> 20]
        except Exception: r += [None, None]
        return r
    def ip(s, there): import socket; k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); k.connect((there, 9)); return k.getsockname()[0]
class Far:
    "the same, for a computer that is reached through a program's stdin and stdout"
    def __init__(s, command, *a): s.p = sp.Popen(command, stdin=sp.PIPE, stdout=sp.PIPE); s('__init__', *a)
    def __call__(s, name, *a, **k):
        s.p.stdin.write(base64.b64encode(pickle.dumps((name, a, k), 4)) + b'\n'); s.p.stdin.flush()
        while True:
            l = s.p.stdout.readline()
            if not l: raise RuntimeError('the other computer is gone, code %s' % s.p.poll())
            if l.startswith(b'@@'): break
            sys.stdout.write('far: ' + l.decode('utf-8', 'replace'))
        ok, r = pickle.loads(base64.b64decode(l[2:]))
        if not ok: raise RuntimeError('there: ' + r)
        return r
    def __getattr__(s, name): return lambda *a, **k: s(name, *a, **k)
if __name__ == '__main__':
    import traceback
    out = os.fdopen(os.dup(1), 'wb'); os.dup2(2, 1); me = None
    for l in sys.stdin.buffer:
        name, a, k = pickle.loads(base64.b64decode(l))
        try:
            if name == '__init__': me = Side(*a); r = None
            else: r = getattr(me, name)(*a, **k)
            r = (True, r)
        except Exception: r = (False, traceback.format_exc())
        out.write(b'@@' + base64.b64encode(pickle.dumps(r, 4)) + b'\n'); out.flush()
    if me: me.kill()
