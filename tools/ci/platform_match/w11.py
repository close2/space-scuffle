"""windows-11: the restored window and the least size. w11.py PACKAGE OUT --scenes probe,old:150,start:150,match:150,rdp:200
A picture's coordinates are points here; K is the number of pixels of a point."""
import argparse, json, os, re, secrets, shutil, subprocess as sp, sys, threading, time, traceback
from pathlib import Path
import back
import numpy as np
from PIL import Image, ImageDraw
sys.stdout.reconfigure(encoding='utf-8', errors='replace')
p = argparse.ArgumentParser(); p.add_argument('package', type=Path); p.add_argument('out', type=Path); p.add_argument('--scenes', default='probe'); p.add_argument('--slow', type=float, default=1); p.add_argument('--scale', type=float, default=1); p.add_argument('--inner', default='')
a = p.parse_args(); OUT = a.out.resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time(); WIN = back.OS == 'win'; HERE = Path(__file__).parent; G = dict(k=a.scale, w=None, p=None, q=None, n=0, tag='')
if WIN:
    import ctypes as c, psutil, dpi
    from ctypes import wintypes as wt
    u = back.u; dwm = c.windll.dwmapi
    for f in ('IsZoomed', 'GetDpiForWindow'): getattr(u, f).argtypes = [wt.HWND]
    u.GetWindowRect.argtypes = [wt.HWND, c.c_void_p]; dwm.DwmGetWindowAttribute.argtypes = [wt.HWND, wt.DWORD, c.c_void_p, wt.DWORD]
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()), '%7.1f' % (time.time() - T0), *x, flush=True)
def W(s): time.sleep(s * a.slow)
def until(what, f, to, gap=.2):
    e = time.time() + to * max(1, a.slow)
    while time.time() < e:
        r = f()
        if r: return r
        time.sleep(gap)
    say('NEVER:', what)
CONF = Path(os.environ['APPDATA'] if WIN else os.environ['XDG_CONFIG_HOME']) / 'space-scuffle'
def log(): f = sorted(CONF.glob('log-*.txt')); return f[-1].read_text(encoding='utf-8', errors='replace') if f else ''
def journal(): [say('   |', l[l.index('journal:') + 9:][:220]) for l in log().splitlines() if 'journal:' in l]
def sync(n=2):
    if not WIN: return time.sleep(1.2)
    f = u.SendMessageTimeoutW; q = c.c_size_t(); f.argtypes = [wt.HWND, c.c_uint, c.c_size_t, c.c_size_t, c.c_uint, c.c_uint, c.c_void_p]
    for _ in range(n): f(G['w'].h, 0, 0, 0, 0, 20000, c.byref(q)); time.sleep(.3)
# ---- pictures
def screen():
    if WIN: return back.ImageGrab.grab()
    x = sp.run(['import', '-window', 'root', 'png:-'], capture_output=True).stdout; import io; return Image.open(io.BytesIO(x)).convert('RGB')
def pic(name, at=None):
    "the whole screen; the pointer, which no grab holds, is drawn in as a magenta cross where the system says it is"
    im = screen().convert('RGB'); G['n'] += 1; x, y = at or pointer(); d = ImageDraw.Draw(im); d.line((x - 14, y, x + 14, y), fill=(255, 0, 255)); d.line((x, y - 14, x, y + 14), fill=(255, 0, 255))
    f = f"{a.inner}{G['n']:02}-{G['tag']}-{name}.png"; im.save(OUT / f); say('picture', f, 'pointer', (x, y))
def pointer():
    if WIN: q = wt.POINT(); u.GetCursorPos(c.byref(q)); return q.x, q.y
    return tuple(int(x.split(':')[1]) for x in back.xd('getmouselocation')[:2])
def points(): im = G['w'].shot().convert('RGB'); k = G['k']; return im if k == 1 else im.resize((round(im.width / k), round(im.height / k)), Image.BOX)
def spans(r):
    d = np.diff(np.concatenate(([0], r.astype(int), [0]))); out = []
    for x0, x1 in zip(np.flatnonzero(d == 1), np.flatnonzero(d == -1)):
        if out and x0 - out[-1][1] <= 16: out[-1][1] = x1
        else: out.append([x0, x1])
    return out
def golds():
    "filled golden buttons as (x, y, width, height), in points, from top to bottom"
    q = np.asarray(points()).astype(int); m = (q[..., 0] > 120) & (q[..., 0] > q[..., 2] + 60); out = []
    for y in range(m.shape[0]):
        for x0, x1 in spans(m[y]):
            if x1 - x0 < 90: continue
            for g in out:
                if g[3] >= y - 14 and (abs(g[0] - x0) < 14 or abs(g[1] - x1) < 14): g[3] = y; g[4] += 1; g[0] = min(g[0], x0); g[1] = max(g[1], x1); break
            else: out.append([x0, x1, y, y, 1])
    return [((g[0] + g[1]) // 2, (g[2] + g[3]) // 2, g[1] - g[0], g[3] - g[2]) for g in out if 11 <= g[3] - g[2] <= 56 and g[4] > 8]
def dims(): w, h = G['w'].size(); return w / G['k'], h / G['k']
def start_button(): w, h = dims(); return next((g for g in reversed(golds()) if g[0] > w * .65 and g[1] > h * .7 and g[2] > w * .13), None)
# ---- mouse
def to(x, y): G['w'].move(x * G['k'], y * G['k'])
def click(x, y, b=1, hold=.12): w = G['w']; back.focus(w); to(x, y); sync(); w.button(b, 1); W(hold); w.button(b, 0); sync()
def step(x, y, test, what, wait=10, tries=4):
    for n in range(1, tries + 1):
        click(x, y)
        if until(what + ' (click %d)' % n, test, wait, .3): say('HIT', what, 'at points', (round(x), round(y)), 'clicks', n); return True
    say('MISSED', what); pic('x-' + what.replace(' ', '-'))
# ---- the window
def state(h):
    "what the system says of the window"
    r, v, k = wt.RECT(), wt.RECT(), wt.RECT(); u.GetWindowRect(h, c.byref(r)); dwm.DwmGetWindowAttribute(h, 9, c.byref(v), 16); u.GetClientRect(h, c.byref(k)); o = wt.POINT(0, 0); u.ClientToScreen(h, c.byref(o))
    return dict(window=dpi.rect(r), seen=dpi.rect(v), client=(k.right, k.bottom), client_at=(o.x, o.y), maximised=bool(u.IsZoomed(h)), dpi=u.GetDpiForWindow(h))
def tell(what):
    s = state(G['w'].h); al, wk, d = dpi.monitor(); v, k = s['seen'], s['dpi'] / 96; G['k'] = k; cx, cy = s['client_at']; bottom = (cx, cy, cx + s['client'][0], cy + s['client'][1]); inside = lambda r, R: r[0] >= R[0] and r[1] >= R[1] and r[2] <= R[2] and r[3] <= R[3]
    say('WINDOW', G['tag'], what, s, 'in points %.0f x %.0f' % (s['client'][0] / k, s['client'][1] / k), '; work area', wk, 'screen', al, 'monitor dpi', d, '; frame inside the work area:', inside(v, wk), '; picture inside it:', inside(bottom, wk), '; over by', [wk[0] - v[0], wk[1] - v[1], v[2] - wk[2], v[3] - wk[3]]); return s
def caption():
    "the middle of each button of the title bar, in pixels of the screen: smaller, maximise or restore, close"
    h = G['w'].h; b, r = wt.RECT(), wt.RECT(); dwm.DwmGetWindowAttribute(h, 5, c.byref(b), 16); u.GetWindowRect(h, c.byref(r)); x0, w = r.left + b.left, (b.right - b.left) / 3; y = r.top + (b.top + b.bottom) // 2
    if u.IsZoomed(h): y = max(y, G['w'].org()[1] // 2)
    return [(round(x0 + w * (n + .5)), y) for n in range(3)], dpi.rect(b)
def press_caption(n, what):
    at, b = caption(); back.focus(G['w']); u.SetCursorPos(*at[n]); W(.8); say('title bar button', what, 'at', at[n], 'bounds', b); G['w'].button(1, 1); W(.15); G['w'].button(1, 0); W(2)
def game():
    for x in psutil.process_iter(['name', 'pid']):
        if (x.info['name'] or '').startswith('space-scuffle'): return x
def watch(t0, secs=9):
    "the window from its first moment, every few milliseconds, and pictures of the whole screen beside it"
    seen, pics, stop = [], [], [False]
    def grabber():
        while not stop[0]:
            t = time.time()
            try: pics.append((t - t0, back.ImageGrab.grab().resize((640, 360))))
            except OSError: pass
            time.sleep(max(.02, .1 - (time.time() - t)))
    th = None; w = None; last = None; first = None; e = time.time() + 120
    while time.time() < e:
        if not w:
            x = game()
            if not x: time.sleep(.01); continue
            G['p'] = x; w = back.Win(x.pid); say('program after %.2f s' % (time.time() - t0))
        if not w.h and not w.find(): time.sleep(.004); continue
        if first is None: first = time.time(); e = first + secs; th = threading.Thread(target=grabber); th.start()
        s = state(w.h)
        if s != last: seen.append((time.time() - first, s)); last = s
        time.sleep(.004)
    stop[0] = True; th and th.join(); G['w'] = w
    say('FIRST SEEN %.2f s after the double click; changes:' % ((first or 0) - t0)); [say('   +%.3f s' % t, s) for t, s in seen]
    keep = [x for n, x in enumerate(pics) if n < 2 or n % 3 == 0 or x[0] - (first - t0) < 2][:48]
    if keep:
        sheet = Image.new('RGB', (640 * 6, 375 * ((len(keep) + 5) // 6))); d = ImageDraw.Draw(sheet)
        for n, (t, im) in enumerate(keep): x, y = n % 6 * 640, n // 6 * 375; sheet.paste(im, (x, y + 15)); d.text((x + 4, y + 2), '+%.2f s' % (t - (first - t0)), fill=(255, 255, 0))
        sheet.save(OUT / f"{a.inner}first-{G['tag']}.png")
    return bool(w and w.h)
def fresh_home(): shutil.rmtree(CONF, ignore_errors=True); CONF.mkdir(parents=True); (CONF / 'settings.ron').write_text('{\n    "name": "Ada",\n    "address": "127.0.0.1:7399",\n}', encoding='utf-8')
def launch(package, tag):
    clear(); G['tag'] = tag; fresh_home(); back.u.SetCursorPos(900, 500) if WIN else None; say('LAUNCH', tag, package.name); t0 = time.time()
    if WIN:
        os.startfile(str(package / 'play.bat')); ok = watch(t0)
        if not ok: pic('x-no-window'); raise RuntimeError('no window')
        G['k'] = state(G['w'].h)['dpi'] / 96
    else:
        G['q'] = sp.Popen([str(package / 'space-scuffle'), '--play'], cwd=package, stdout=open(OUT / 'client.log', 'wb'), stderr=sp.STDOUT); G['w'] = back.Win(G['q'].pid); until('window', G['w'].find, 60); W(3)
    until('the start screen', start_button, 60)
def clear():
    if WIN:
        x = game()
        if x: x.kill(); W(1)
        for x in psutil.process_iter(['name', 'pid', 'cmdline']):
            if (x.info['name'] or '').lower() == 'cmd.exe' and 'play.bat' in ' '.join(x.info['cmdline'] or []): x.kill(); say('black window closed')
    elif G['q']: G['q'].kill(); G['q'].wait(); G['q'] = None
def closed(what):
    try: G['p'].wait(25); W(2); say('CLOSED by', what, '; last of the log:', log().splitlines()[-1][-90:]); return True
    except psutil.TimeoutExpired: say('STILL RUNS after', what)
def set_scale(k):
    if not WIN or a.inner: return True
    try: say('scale was', dpi.scale(), '; set', k, 'returned', dpi.set_scale(k))
    except Exception as x: say('SCALE', k, 'not set:', repr(x)); return False
    time.sleep(5); probe(str(k)); return dpi.scale()[0] == k
def probe(tag): r = sp.run([sys.executable, str(HERE / 'dpi.py'), 'probe', tag], capture_output=True, text=True); say((r.stdout + r.stderr[-600:]).strip())
# ---- scenes
# ---- windows-11
def absolute(x, y): w, h = u.GetSystemMetrics(0), u.GetSystemMetrics(1); u.mouse_event(0x8001, int((x * 65536 + 32768) // w), int((y * 65536 + 32768) // h), 0, 0)
def hit(x, y):
    f = u.SendMessageTimeoutW; q = c.c_size_t(); f.argtypes = [wt.HWND, c.c_uint, c.c_size_t, c.c_size_t, c.c_uint, c.c_uint, c.c_void_p]; f(G['w'].h, 0x84, 0, ((int(y) & 0xFFFF) << 16) | (int(x) & 0xFFFF), 0, 5000, c.byref(q))
    u.WindowFromPoint.restype = wt.HWND; u.WindowFromPoint.argtypes = [wt.POINT]; u.GetAncestor.restype = wt.HWND; u.GetAncestor.argtypes = [wt.HWND, c.c_uint]; top = u.GetAncestor(u.WindowFromPoint(wt.POINT(int(x), int(y))), 2)
    return {1: 'picture', 2: 'title bar', 8: 'minimise', 9: 'maximise', 20: 'close', 12: 'top edge', 17: 'lower right corner', 11: 'right edge', 15: 'lower edge', 18: 'outside', 0: 'nowhere'}.get(q.value, q.value), 'ours on top' if top == G['w'].h else 'ANOTHER WINDOW THERE'
def buttons(): at, _ = caption(); sw, sh = u.GetSystemMetrics(0), u.GetSystemMetrics(1); say('title bar buttons', [(p, hit(*p), 'on the screen' if 0 <= p[0] < sw and 0 <= p[1] < sh else 'OFF THE SCREEN') for p in at])
def look(what, name=None): sync(3); s = tell(what); buttons(); pic(name or what.replace(' ', '-').replace('%', '')); return s
def set_to(k): say('scale was', dpi.scale(), '; set', k, 'returned', dpi.set_scale(k)); time.sleep(6); [say('   |', l[l.index('journal:') + 9:][:160]) for l in log().splitlines()[-40:] if 'Window:' in l][-3:]
def corner_drag(to_w=400, to_h=300):
    "the lower right corner, with real mouse events, towards a picture of TO_W x TO_H points"
    back.focus(G['w']); s = state(G['w'].h); k = s['dpi'] / 96; x, y = s['seen'][2] - 1, s['seen'][3] - 1
    for dx, dy in ((0, 0), (2, 2), (-2, -2), (4, 4), (1, -1)):
        absolute(x + dx, y + dy); time.sleep(.3)
        if hit(x + dx, y + dy)[0] == 'lower right corner': x += dx; y += dy; break
    say('corner taken at', pointer(), hit(x, y)); X, Y = s['client_at'][0] + to_w * k, s['client_at'][1] + to_h * k; G['w'].button(1, 1); time.sleep(.3)
    for n in range(1, 31): absolute(x + (X - x) * n / 30, y + (Y - y) * n / 30); time.sleep(.05)
    time.sleep(1); h = state(G['w'].h); G['w'].button(1, 0); time.sleep(1); say('dragged to', pointer(), '; while held', h['client'], 'pixels')
def key(k): w = G['w']; back.focus(w); w.key(k, 1); W(.15); w.key(k, 0); sync(); W(1)
def chord(mod, k): u.keybd_event(mod, 0, 0, 0); time.sleep(.1); u.keybd_event(k, 0, 1, 0); time.sleep(.1); u.keybd_event(k, 0, 3, 0); u.keybd_event(mod, 0, 2, 0); time.sleep(2)
def into_match(): b = start_button(); ok = b and step(*b[:2], lambda: 'A match begins' in log(), 'Start', 60, 2); ok and until('the ground is drawn', lambda: (lambda q: q[q.shape[0] // 8:q.shape[0] // 2].mean() > 45)(np.asarray(points())), 240, 1); W(6); return ok
def base():
    "the middle of the base's blue frame, in points"
    w, h = dims(); q = np.asarray(points()).astype(int)[int(h / 12):int(h / 2)]; r, g, b = q[..., 0], q[..., 1], q[..., 2]; Y, X = np.nonzero((b > 170) & (b - r > 90) & (g > 90) & (g < 170) & (r < 110))
    return (float(np.median(X)), float(np.median(Y)) + int(h / 12)) if len(X) > 200 else (w * .4, h * .4)
def hud(what):
    look(what); w, h = dims(); key('i'); pic(what.replace(' ', '-') + '-workers'); key('BackSpace'); W(1); at = base(); say('base at', at); click(*at); W(1); key('q'); key('q'); W(1); pic(what.replace(' ', '-') + '-base')
    click(w - 35, 12); W(2); pic(what.replace(' ', '-') + '-menu'); key('Escape'); W(1)
def t_win(k, scale=True):
    scale and set_scale(k); launch(a.package, f'win{k}'); s = look('after the start', 'start'); say('Start found', start_button())
    if s['maximised']: press_caption(1, 'restore'); look('restored'); say('Start found', start_button()); join_page('restored'); press_caption(1, 'maximise'); look('maximised again'); press_caption(1, 'restore'); look('restored again')
    corner_drag(); look('setup page after the drag'); say('Start found', start_button()); join_page('least'); press_caption(1, 'maximise'); look('maximised from the least'); press_caption(1, 'restore'); look('restored to the least')
    journal(); press_caption(2, 'close'); closed('the X of the title bar')
    launch(a.package, f'play{k}'); state(G['w'].h)['maximised'] and press_caption(1, 'restore'); tell('before the click on Start'); into_match(); look('match')
    corner_drag(); hud('match after the drag'); press_caption(1, 'maximise'); look('match maximised'); journal(); clear()
def t_change(k):
    "A: starts maximised at K, 100 % and back, maximised; B: the same restored; C: starts at 100 %, K and back"
    set_scale(k); launch(a.package, 'changeA'); tell('started'); set_to(100); look(f'maximised {k} to 100'); say('Start found', start_button()); press_caption(1, 'restore or maximise'); look('its other state at 100'); corner_drag(); look('at 100 after the drag')
    set_to(k); look(f'least at 100 to {k}'); corner_drag(); look(f'at {k} after the drag'); join_page('after the changes'); press_caption(1, 'maximise'); look('maximised'); journal(); clear()
    set_scale(k); launch(a.package, 'changeB'); press_caption(1, 'restore'); look('restored'); set_to(100); look(f'restored {k} to 100'); corner_drag(1100, 600); look('at 100 made 1100 x 600'); set_to(k); look(f'from 100 to {k}'); corner_drag(); look(f'at {k} after the drag'); journal(); clear()
    set_scale(100); launch(a.package, 'changeC'); tell('started'); set_to(k); look(f'usual size 100 to {k}'); say('Start found', start_button()); chord(0x5B, 0x26); look('after Windows and Up'); press_caption(1, 'restore or maximise'); look('its other state'); set_to(100); look(f'{k} to 100'); journal()
    into_match(); set_to(k); look(f'match 100 to {k}'); hud('match'); set_to(100); look(f'match {k} to 100'); journal(); clear()
def t_lowres():
    "a screen of 1024 x 768 at 100 %"
    set_scale(100); say(sp.run(['pwsh', '-NoProfile', '-Command', 'Set-DisplayResolution -Width 1024 -Height 768 -Force'], capture_output=True, text=True).stdout.strip()); W(4)
    try: t_win(1024, False)
    finally: sp.run(['pwsh', '-NoProfile', '-Command', 'Set-DisplayResolution -Width 1920 -Height 1080 -Force']); W(4)
def t_topbar(k):
    set_scale(k); px = 48 * k // 100; b = sp.Popen([sys.executable, str(HERE / 'topbar.py'), str(px), '400']); time.sleep(4); probe('with a bar at the top')
    try:
        launch(a.package, 'topbar'); look('started'); press_caption(1, 'restore'); s = look('restored'); wk = dpi.monitor()[1]; say('TITLE BAR from', s['seen'][1], 'to', s['client_at'][1], 'work area from', wk[1], ': hidden', max(0, min(wk[1], s['client_at'][1]) - s['seen'][1]), 'of', s['client_at'][1] - s['seen'][1], 'pixels')
        say('Start found', start_button()); chord(0x5B, 0x26); look('after Windows and Up'); chord(0x5B, 0x28); look('after Windows and Down'); journal()
    finally: clear(); b.terminate(); b.wait(); sp.run([sys.executable, str(HERE / 'topbar.py'), '0', '0']); time.sleep(3)
def t_probe():
    say('screen', back.screen(), 'console session', c.windll.kernel32.WTSGetActiveConsoleSessionId()); say(sp.run('query session & ver', shell=True, capture_output=True, text=True).stdout)
    probe('as found')
    try: say('modes', dpi.modes()); say('scales (now, offered)', dpi.scale(), 'raw', dpi.scales())
    except Exception as x: say('no scale to read:', repr(x))
    G['tag'] = 'probe'; pic('as-found')
    for k in (150, 175, 200):
        set_scale(k); pic(f'set-{k}')
    set_scale(100)
def t_old(k):
    ok = set_scale(k); launch(Path(os.environ['OLD']), f'old{k}'); tell('after the start'); pic('start')
    b = start_button(); say('Start found in the picture', b); at, _ = caption(); say('title bar buttons at', at)
    click(*(b[:2] if b else (1062, 604))); say('a click on Start', 'begins a match' if until('a match', lambda: 'A match begins' in log(), 15) else 'begins none'); journal(); clear()
def t_start(k):
    set_scale(k); launch(a.package, f'new{k}'); s = tell('after the start'); pic('start'); say('Start found', start_button())
    if s['maximised']:
        press_caption(1, 'restore'); sync(3); tell('restored'); pic('restored'); b = start_button(); say('Start found', b)
        x, y = G['w'].org(); back.focus(G['w']); u.SetCursorPos(x + 400, y - 20); W(.5); [(G['w'].button(1, 1), time.sleep(.05), G['w'].button(1, 0), time.sleep(.08)) for _ in range(2)]; W(2); sync(3); tell('after a double click on the title bar')
        press_caption(1, 'restore'); sync(3); r = state(G['w'].h); u.SetWindowPos(G['w'].h, None, r['window'][0] - r['seen'][0], 0, 0, 0, 0x5); W(1); sync(3); tell('the restored window put by us into the corner of the screen'); pic('restored-in-corner'); say('Start found', start_button())
        join_page('restored'); press_caption(1, 'maximise'); sync(3); tell('maximised again'); pic('maximised-again')
    join_page('first'); b = start_button(); pic('join-page'); click(*b[:2]); W(3); pic('join-pressed'); x = start_button(); say('the Join button before and after the click', b, x)
    press_caption(2, 'close'); closed('the X of the title bar')
    journal(); launch(a.package, f'again{k}'); tell('second start'); b = start_button(); step(*b[:2], lambda: 'A match begins' in log(), 'Start', 30, 2); W(5); pic('loading-or-match'); journal(); clear()
def tab():
    "the chosen tab: the topmost long golden line of the picture, as (x0, x1, y)"
    q = np.asarray(points()).astype(int); m = (q[..., 0] > 110) & (q[..., 0] > q[..., 2] + 50); w, h = dims()
    for y in range(int(h * .4)):
        for x0, x1 in spans(m[y]):
            if x1 - x0 > w * .2: return int(x0), int(x1), y
def join_page(what):
    "the third tab"
    w, h = dims(); g = tab(); say('chosen tab', g, 'golds', [tuple(map(int, x)) for x in golds()]); bx = start_button(); x = bx[0] - 20 if bx else w * .78
    step(x, g[2] + 12, lambda: (lambda g: g and g[0] < x < g[1])(tab()), f'Join tab {what}'); W(1)
def t_join(): launch(a.package, 'join'); join_page('first'); b = start_button(); pic('join-page'); click(*b[:2]); W(3); pic('join-pressed'); say(b, start_button()); clear()
def drag(x, y, X, Y, name):
    w = G['w']; back.focus(w); to(x, y); sync(); w.button(1, 1); sync()
    for n in (1, 2, 3, 4): to(x + (X - x) * n / 4, y + (Y - y) * n / 4); sync(1)
    sync(); pic(name + '-held'); w.button(1, 0); sync(3); W(1); pic(name)
def t_match(k):
    set_scale(k); launch(a.package, f'match{k}'); WIN and tell('before the match'); b = start_button(); step(*b[:2], lambda: 'A match begins' in log(), 'Start', 60, 2)
    until('the ground is drawn', lambda: np.asarray(points())[60:400].mean() > 45, 240, 1); W(20); w, h = dims(); say('points', w, h); to(w / 2, h * .2); sync(3); pic('match')
    f = w / 1280; BX = [float(x) for x in os.environ.get('BOX', '440,190,560,330').split(',')]; MV = [float(x) for x in os.environ.get('MOVE', '760,330').split(',')]
    drag(*BX, 'box'); click(*MV, b=3); pic('move-at-once'); W(4); pic('move-4s'); W(25); pic('move-29s')
    say('menu: golds before', golds()); mid = lambda: [g for g in golds() if abs(g[0] - w / 2) < 30 and g[2] > 180 and g[1] < h * .5]
    step(w - 35, 12, mid, 'Menu', 30, 3); W(1); pic('menu'); g = mid(); say('menu golds', g); y = g[0][1]
    step(w / 2, y - 76, lambda: start_button() or (mid() or [(0, y)])[0][1] < y - 20, 'Leave the match', 30, 3); W(1)
    if not start_button(): pic('leave-question'); y = mid()[0][1]; step(w / 2, y + 76, start_button, 'Yes, leave', 30, 3)
    W(4); pic('left'); journal(); clear()
def t_hundred():
    set_scale(100); launch(a.package, 'new100'); tell('after the start'); pic('start'); say('Start found', start_button()); journal(); clear()
def t_small():
    "a screen of 1024 x 768 at 100 %"
    say(sp.run(['pwsh', '-NoProfile', '-Command', 'Set-DisplayResolution -Width 1024 -Height 768 -Force'], capture_output=True, text=True).stdout.strip()); W(4); launch(a.package, 'small'); tell('after the start'); pic('start'); journal(); clear()
    sp.run(['pwsh', '-NoProfile', '-Command', 'Set-DisplayResolution -Width 1920 -Height 1080 -Force'])
def ps(t, name='ps'):
    r = sp.run(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', t], capture_output=True, text=True, errors='replace'); say(name, r.returncode, (r.stdout + r.stderr).strip()[-900:])
def sessions(): return sp.run('query session', shell=True, capture_output=True, text=True).stdout
def player_active(): return re.search(r'player\s+(\d+)\s+Active', sessions(), re.I)
def log_off():
    m = re.search(r'player\s+(\d+)\s', sessions(), re.I); m and sp.run(['logoff', m[1]]); until('logged off', lambda: 'player' not in sessions(), 60, 1); [x.kill() for x in psutil.process_iter(['name']) if (x.info['name'] or '').lower() in ('mstsc.exe', 'wfreerdp.exe', 'sdl-freerdp.exe', 'sdl3-freerdp.exe')]; time.sleep(3)
def log_on(command, what):
    try: sp.Popen(command, stdout=open(Path(os.environ['RUNNER_TEMP']) / f'{what}.log', 'wb'), stderr=sp.STDOUT)
    except OSError as x: say('no client:', what, repr(x)); return False
    if not until('the session ' + what, player_active, 40, 1):
        pic('outer-' + what); u.keybd_event(0x25, 0, 0, 0); u.keybd_event(0x25, 0, 2, 0); u.keybd_event(0x0D, 0, 0, 0); u.keybd_event(0x0D, 0, 2, 0)
        if not until('the session after Enter, ' + what, player_active, 25, 1): pic('outer-none-' + what); return False
    say(sessions()); time.sleep(20); return True
def inside(scenes, tag, to):
    "this same program in the session of the player"
    done = OUT / 'inner.done'; done.unlink(missing_ok=True); f = OUT / f'inner-{tag}.log'; bat = OUT / 'inner.cmd'
    bat.write_bytes(f'@chcp 65001 >nul\r\ncd /d "{HERE}"\r\n"{sys.executable}" w11.py "{a.package}" "{OUT}" --scenes {scenes} --inner {tag}- > "{f}" 2>&1\r\necho done> "{done}"\r\n'.encode('utf-8'))
    ps(f"""$x=New-ScheduledTaskAction -Execute cmd.exe -Argument '/c "{bat}"'; $p=New-ScheduledTaskPrincipal -UserId player -LogonType Interactive -RunLevel Highest; Register-ScheduledTask inner -Action $x -Principal $p -Force | Out-Null; Start-ScheduledTask inner""", 'task')
    until('the end inside', done.exists, to, 1); r = f.read_text(encoding='utf-8', errors='replace') if f.exists() else ''; say('INSIDE', tag); print(r, flush=True); m = re.search(r'GetDpiForWindow (\d+)', r); return int(m[1]) if m else 0
def t_rdp(k):
    "a new log-on of a user of this throw-away computer, through the system's own remote desktop on itself, whose own scaling is K"
    os.environ['PW'] = 'A1!' + secrets.token_urlsafe(18); lp = k * 96 // 100; G['tag'] = f'rdp{k}'; ignore = "'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Terminal Server\\WinStations'"
    ps(f"""$ErrorActionPreference='Continue'; New-LocalUser player -Password (ConvertTo-SecureString $env:PW -AsPlainText -Force) | Out-Null; Add-LocalGroupMember Administrators player; Add-LocalGroupMember 'Remote Desktop Users' player
Set-ItemProperty 'HKLM:\\SYSTEM\\CurrentControlSet\\Control\\Terminal Server' fDenyTSConnections 0; Set-ItemProperty {ignore} IgnoreClientDesktopScaleFactor 1 -Type DWord
reg add "HKCU\\Software\\Microsoft\\Terminal Server Client" /v AuthenticationLevelOverride /t REG_DWORD /d 0 /f
reg add "HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\OOBE" /v DisablePrivacyExperience /t REG_DWORD /d 1 /f
Start-Service TermService; cmdkey /generic:TERMSRV/127.0.0.2 /user:player /pass:$env:PW""", 'prepare')
    (OUT / 'inner.json').write_text(json.dumps({x: os.environ[x] for x in ('SSFAKE', 'OLD', 'VKDIR', 'BOX', 'MOVE') if x in os.environ})); want = lp; got = 0; ms = ['mstsc', '/v:127.0.0.2', '/f']
    rdp = OUT / 'k.rdp'; rdp.write_text(f'full address:s:127.0.0.2\nusername:s:player\nscreen mode id:i:2\ndesktopwidth:i:1920\ndesktopheight:i:1080\ndesktopscalefactor:i:{k}\ndevicescalefactor:i:100\nauthentication level:i:0\nprompt for credentials:i:0\nredirectclipboard:i:0\nredirectprinters:i:0\nredirectsmartcards:i:0\nredirectwebauthn:i:0\ndrivestoredirect:s:\naudiomode:i:2\n')
    mark = f"""$s=(Get-LocalUser player).SID.Value; reg add "HKU\\$s\\Control Panel\\Desktop" /v LogPixels /t REG_DWORD /d {lp} /f; reg add "HKU\\$s\\Control Panel\\Desktop" /v Win8DpiScaling /t REG_DWORD /d 1 /f; reg query "HKU\\$s\\Control Panel\\Desktop\\PerMonitorSettings" /s"""
    ps(f"Remove-ItemProperty {ignore} IgnoreClientDesktopScaleFactor", 'the client decides')
    if got != want:
        log_off(); m = Path('C:/msys64'); r = sp.run([str(m / 'usr/bin/bash.exe'), '-lc', 'pacman -Sy --noconfirm --needed mingw-w64-ucrt-x86_64-freerdp 2>&1 | tail -3; ls /ucrt64/bin | grep -i freerdp.*exe'], capture_output=True, text=True, errors='replace', timeout=400); say('freerdp', r.stdout[-600:])
        for n in ('wfreerdp.exe', 'sdl3-freerdp.exe', 'sdl-freerdp.exe', 'sdl2-freerdp.exe'):
            e = m / 'ucrt64/bin' / n
            if got == want or not e.exists(): continue
            if log_on([str(e), '/v:127.0.0.1', '/u:player', '/p:' + os.environ['PW'], '/size:1920x1080', f'/scale-desktop:{k}', '/scale-device:100', '/cert:ignore'], n[:-4]): got = inside('none', n[:-4], 60)
    say('SCALING IN THE NEW SESSION', got, 'dpi, wanted', want); pic('outer')
    if got == want: inside(f'win:{k}', f'rdp{k}', 1200); pic('outer-end')
    log_off()
def t_none():
    try: say('scales in this session', dpi.scale())
    except Exception as x: say(repr(x))
def loader():
    "software Vulkan for the whole computer, with the layer that calls it a card (draws twice as fast as Windows' own drawer)"
    import winreg as r
    d = Path(os.environ['VKDIR']); shutil.copy(d / 'vulkan-1.dll', Path(os.environ['SystemRoot']) / 'System32/vulkan-1.dll')
    for kind, f in (('Drivers', 'lvp_icd.x86_64.json'), ('ImplicitLayers', 'ssfake.json')): r.SetValueEx(r.CreateKeyEx(r.HKEY_LOCAL_MACHINE, 'SOFTWARE\\Khronos\\Vulkan\\' + kind, 0, r.KEY_ALL_ACCESS | r.KEY_WOW64_64KEY), str(d / f), 0, r.REG_DWORD, 0)
    os.environ['SSFAKE'] = 'card'; say('software Vulkan set up')
if a.inner:
    f = OUT / 'inner.json'; os.environ.update(json.loads(f.read_text())); probe('inside ' + a.inner); G['tag'] = 'inside'; pic('desktop')
elif WIN and os.environ.get('VKDIR'): loader()
for name in a.scenes.split(','):
    n, _, k = name.partition(':'); say('==== SCENE', name)
    try: globals()['t_' + n](*([int(k)] if k else []))
    except Exception:
        say('ERROR in', name, traceback.format_exc())
        try: pic('x-error')
        except Exception as x: say(repr(x))
        clear()
for l in log().splitlines():
    if re.search(r' ERROR |panic', l): say('  note', l[:300])
say('end')
