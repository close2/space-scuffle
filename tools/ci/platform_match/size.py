"""mac-3: the first window, zoomed and not, its least size and full screen, on several sizes of the runner's screen.
size.py FOLDER OUT [parts]"""
import os, re, subprocess as sp, sys, threading, time, traceback
from pathlib import Path
import back, ocr, Quartz as Q
import numpy as np
from PIL import Image
sys.stdout.reconfigure(encoding='utf-8', errors='replace'); FOLDER, OUT = Path(sys.argv[1]), Path(sys.argv[2]).resolve(); OUT.mkdir(parents=True, exist_ok=True); T0 = time.time(); N = [0]
CONF = Path.home() / 'Library/Application Support/space-scuffle'; W = back.Win(0); BAR = 28; VIS = [0, 0, 0, 0]; SCREEN = [0, 0]
def say(*x): print(time.strftime('%H:%M:%S', time.gmtime()), '%6.1f' % (time.time() - T0), *x, flush=True)
def sh(*c, to=60, quiet=False):
    try: r = sp.run(c, capture_output=True, text=True, errors='replace', timeout=to); t = (r.stdout + r.stderr).strip()
    except sp.TimeoutExpired: t = 'NO ANSWER'
    if not quiet: say('$', ' '.join(map(str, c))[:160], '->', t[-1800:])
    return t
def desk(name):
    N[0] += 1; f = OUT / f'{N[0]:03}-{name}.png'; sp.run(['screencapture', '-x', str(f)], capture_output=True); say('picture', f.name); return f
# ---- the screen
def visible():
    "frame, free part (without menu bar and Dock) and scale, from a new program: an old one may keep old figures"
    r = sp.run([sys.executable, '-c', 'import AppKit\nfor s in AppKit.NSScreen.screens():\n f=s.frame();v=s.visibleFrame();print(int(f.size.width),int(f.size.height),int(v.origin.x),int(f.size.height-v.origin.y-v.size.height),int(v.size.width),int(v.size.height),s.backingScaleFactor())'], capture_output=True, text=True)
    say('NSScreen: width height | free part x y w h | scale:', r.stdout.strip(), r.stderr.strip()[-300:]); q = r.stdout.split(); SCREEN[:] = map(int, q[:2]); VIS[:] = map(int, q[2:6])
def mode(w, h):
    d = Q.CGMainDisplayID(); m = [m for m in Q.CGDisplayCopyAllDisplayModes(d, {Q.kCGDisplayShowDuplicateLowResolutionModes: True}) if (Q.CGDisplayModeGetWidth(m), Q.CGDisplayModeGetHeight(m)) == (w, h)]
    say('MODE', w, h, 'error', Q.CGDisplaySetDisplayMode(d, m[0], None) if m else 'not offered'); time.sleep(5); visible(); return bool(m)
def machine():
    sh('sw_vers'); sh('system_profiler', 'SPDisplaysDataType'); sh('defaults', 'read', 'com.apple.dock', 'autohide'); sh('defaults', 'read', 'com.apple.dock', 'tilesize'); sh('defaults', 'read', '-g', 'AppleActionOnDoubleClick')
    ms = Q.CGDisplayCopyAllDisplayModes(Q.CGMainDisplayID(), {Q.kCGDisplayShowDuplicateLowResolutionModes: True}) or []
    say('modes', sorted({(Q.CGDisplayModeGetWidth(m), Q.CGDisplayModeGetHeight(m), Q.CGDisplayModeGetPixelWidth(m)) for m in ms})); visible(); desk('screen-as-found')
# ---- the window
def frame(): W.find(); b = W.b; return tuple(int(b[k]) for k in ('X', 'Y', 'Width', 'Height')) if b else None
def full(f): return f[3] >= SCREEN[1] and f[2] >= SCREEN[0]
def geo(what):
    f = frame()
    if not f: return say('GEO', what, 'NO WINDOW')
    x, y, w, h = f; t = 0 if full(f) else BAR
    say('GEO', what, '| frame', f, '| picture', (w, h - t), '| over the free part: left', VIS[0] - x, 'top', VIS[1] - y, 'right', x + w - VIS[0] - VIS[2], 'bottom', y + h - VIS[1] - VIS[3], '| fills it:', f == tuple(VIS), '| full screen:', full(f), '| front', W.active()); return f
class Trace:
    "every change of the window's place and size while something is done"
    def __enter__(s):
        s.on = True; s.out = []; s.t0 = time.time(); s.w = back.Win(W.pid)
        def go():
            last = None
            while s.on:
                if not s.w.pid: s.w.pid = pid() or 0
                i = s.w.info() if s.w.pid else None
                if i:
                    b = i['kCGWindowBounds']; f = tuple(int(b[k]) for k in ('X', 'Y', 'Width', 'Height')) + (bool(i.get('kCGWindowIsOnscreen')),)
                    if f != last: s.out.append((round(time.time() - s.t0, 2), f)); last = f
                time.sleep(.03)
        s.th = threading.Thread(target=go, daemon=True); s.th.start(); return s
    def __exit__(s, *a): s.on = False; s.th.join(2); o = s.out; say('TRACE', len(o), 'changes:', o if len(o) < 14 else o[:6] + ['...'] + o[-6:])
def pic(name=None):
    "the window's picture without its title bar"
    f = frame(); p = f'/tmp/size-{os.getpid()}.png'; sp.run(['screencapture', '-x', '-o', f'-l{W.h}', p], capture_output=True); im = Image.open(p).convert('RGB'); im.load(); os.remove(p)
    if name: N[0] += 1; im.save(OUT / f'{N[0]:03}-{name}.png'); say('shot', f'{N[0]:03}-{name}.png', 'pixels', im.size, 'picture of the game', (im.width, im.height - (0 if full(f) else BAR)), 'for points', f[2:])
    return im if full(f) else im.crop((0, im.height - f[3] + BAR, im.width, im.height))
def at(x, y): W.at = (x, y); W.mouse(Q.kCGEventMouseMoved if W.down is None else Q.kCGEventLeftMouseDragged, 0)
def press(n=1):
    "one click or several quick ones where the pointer is"
    for k in range(1, n + 1):
        for t in (Q.kCGEventLeftMouseDown, Q.kCGEventLeftMouseUp): e = Q.CGEventCreateMouseEvent(None, t, W.at, 0); Q.CGEventSetIntegerValueField(e, Q.kCGMouseEventClickState, k); W.post(e); time.sleep(.06)
def click(x, y, b=1):
    "a point of the game's picture"
    f = frame(); at(f[0] + x, f[1] + y + (0 if full(f) else BAR)); time.sleep(.35); W.button(b, 1); time.sleep(.12); W.button(b, 0); time.sleep(.4)
def key(k, *mods, hold=.1):
    for m in mods: W.key(m, 1); time.sleep(.08)
    W.key(k, 1); time.sleep(hold); W.key(k, 0); time.sleep(.08)
    for m in reversed(mods): W.key(m, 0); time.sleep(.08)
def drag(x, y, x2, y2, steps=30):
    at(x, y); time.sleep(.5); W.button(1, 1); time.sleep(.3)
    for k in range(1, steps + 1): at(x + (x2 - x) * k / steps, y + (y2 - y) * k / steps); time.sleep(.03)
    time.sleep(.5); W.button(1, 0); time.sleep(1)
def corner(w, h, what):
    "the lower right corner drawn by the mouse until the whole window would be w x h points"
    f = frame()
    for off in (2, 1, 4, 0):
        with Trace(): drag(f[0] + f[2] - off, f[1] + f[3] - off, f[0] + w, f[1] + h)
        g = frame()
        if g != f: break
        say('the corner was not caught', off, 'inside')
    time.sleep(1); geo(f'{what}: corner drawn to {w}x{h}'); return g
def green(*mods):
    f = frame(); at(f[0] + 60, f[1] + 14); [W.key(m, 1) for m in mods]; time.sleep(.2); press(); time.sleep(.1); [W.key(m, 0) for m in mods]; time.sleep(3)
def bar(n=2): f = frame(); at(f[0] + f[2] // 2 + 150, f[1] + 14); time.sleep(.4); press(n); time.sleep(3)
# ---- the game
def pid(): r = sh('pgrep', '-x', 'space-scuffle', quiet=True).split(); return int(r[-1]) if r else None
def newest(): L = sorted(CONF.glob('log-*.txt')); return L[-1].read_text(errors='replace') if L else ''
def spans(r):
    d = np.diff(np.concatenate(([0], r.astype(int), [0]))); out = []
    for x0, x1 in zip(np.flatnonzero(d == 1), np.flatnonzero(d == -1)):
        if out and x0 - out[-1][1] <= 16: out[-1][1] = x1
        else: out.append([x0, x1])
    return out
def golds(im):
    "centres and sizes of the filled golden buttons"
    q = np.asarray(im).astype(int); m = (q[..., 0] > 120) & (q[..., 0] > q[..., 2] + 60); out = []
    for y in range(m.shape[0]):
        for x0, x1 in spans(m[y]):
            if x1 - x0 < 90: continue
            for g in out:
                if g[3] >= y - 14 and (abs(g[0] - x0) < 14 or abs(g[1] - x1) < 14): g[3] = y; g[4] += 1; g[0] = min(g[0], x0); g[1] = max(g[1], x1); break
            else: out.append([x0, x1, y, y, 1])
    return [tuple(map(int, ((g[0] + g[1]) // 2, (g[2] + g[3]) // 2, g[1] - g[0], g[3] - g[2]))) for g in out if 18 <= g[3] - g[2] <= 56 and g[4] > 8]
def big():
    "the lowest wide golden button of a page: Start, Host or Join"
    im = pic(); g = [g for g in golds(im) if g[2] > 110 and g[1] > im.height * .7 and g[0] > im.width * .6]; return max(g, key=lambda g: g[1], default=None)
def start(page, what):
    CONF.mkdir(parents=True, exist_ok=True); d = dict(faction='standard_automaton', opponent='standard_swarm', strength='easy', map='maps/sunken_quarry.scmap.ron', name='Ada', page=page, port='7250', address='127.0.0.1')
    (CONF / 'settings.ron').write_text('{\n' + ''.join(f'    "{k}": "{v}",\n' for k, v in d.items()) + '}'); W.pid = 0; W.down = None; W.held = 0
    with Trace():
        sh('open', FOLDER / 'play.command', quiet=True); e = time.time() + 90
        while time.time() < e:
            W.pid = pid() or 0
            if W.pid and W.find(): break
            time.sleep(.2)
        else: desk('x-no-game'); raise RuntimeError('no game')
        time.sleep(6)
    say('START', what, 'page', page, '| in front by itself', W.active()); say([l[-160:] for l in newest().splitlines() if 'Window:' in l or 'WARN' in l or 'ERROR' in l]); back.focus(W); geo(what + ' first'); desk(what + '-first')
def quit_():
    back.focus(W); key('q', 'cmd'); e = time.time() + 15
    while time.time() < e and pid(): time.sleep(.3)
    if pid(): say('Cmd+Q DID NOT END IT'); os.kill(pid(), 9); time.sleep(1)
    say('last words of the log', newest().splitlines()[-1][-200:]); sh('killall', 'Terminal', quiet=True); time.sleep(2)
def clock():
    "the match clock in seconds, from the top row"
    m = re.search(r'/ *\d+ +(\d{1,2}) ?: ?(\d) ?(\d)', ocr.read(pic())['raw']); return int(m[1]) * 60 + int(m[2] + m[3]) if m else None
def begin(what):
    "a real click on Start; whether the match comes"
    g = big(); say('Start stands at', g)
    if not g: pic('x-no-start'); return False
    for n in (1, 2):
        click(g[0], g[1]); e = time.time() + 75
        while time.time() < e:
            if clock() is not None: say('START HIT by click', n, '-', what); time.sleep(2); return True
            if time.time() > e - 60 and big(): break
            time.sleep(.5)
        say('START NOT HIT by click', n, what); desk('x-start-not-hit')
    return False
def join(what):
    g = big(); a = pic('join-' + what); say('Join stands at', g)
    if not g: return
    click(g[0], g[1]); time.sleep(2.5); b = pic('join-pressed-' + what); say('JOIN', what, '| share of the picture changed', round(float((np.abs(np.asarray(a).astype(int) - np.asarray(b)) > 40).any(2).mean()), 4), '| golden buttons now', golds(b)); desk('join-pressed-' + what)
def zooms(what):
    "Option with the green button, the title bar drawn by the mouse, double clicks on it; it ends not zoomed"
    f = geo(what + ' before'); usual = f[2:] == (1280, 748); green('alt'); g = geo(what + ' Option+green'); desk(what + '-option-green')
    if usual: green('alt'); g = geo(what + ' Option+green again')
    x, y = g[0] + g[2] // 2 + 150, g[1] + 14; drag(x, y, x + 24, y + 30); geo(what + ' title bar drawn by 24, 30'); g = frame(); x, y = g[0] + g[2] // 2 + 150, g[1] + 14; drag(x, y, x - 24, y - 30); geo(what + ' drawn back')
    with Trace(): bar()
    geo(what + ' double click'); desk(what + '-double-click')
    with Trace(): bar()
    geo(what + ' double click again'); desk(what + '-double-click-again')
def leave_full(what):
    "the pointer to the upper edge until the title bar comes down, a click on its green button; the system's own means only if that fails"
    for y in (39, 14, 46):
        at(60, 200); time.sleep(.3); at(60, 2); time.sleep(.3); at(60, 0); time.sleep(2); desk(what + '-full-top')
        at(60, y); time.sleep(.25); press(); time.sleep(5)
        if not full(frame()): return say('LEFT FULL SCREEN by the green button at height', y)
    say('BY ACCESSIBILITY', back.osa(f'tell application "System Events" to set value of attribute "AXFullScreen" of window 1 of (first process whose unix id is {W.pid}) to false')); time.sleep(5)
def fullscreen(what):
    f = geo(what + ' before full screen')
    with Trace(): green(); time.sleep(3)
    geo(what + ' full screen'); desk(what + '-full'); say('clock', clock())
    with Trace(): leave_full(what)
    g = geo(what + ' back from full screen'); desk(what + '-full-back'); say('AS BEFORE' if f == g else 'NOT AS BEFORE', what, f, g)
def spot(dx, dy):
    "a place of the world near the start, from its offset in a view 272 points high"
    f = frame(); w, h = f[2], f[3] - (0 if full(f) else BAR); k = (h - 208) / 272; return round(w / 2 + dx * k), round(28 + (h - 208) / 2 + dy * k)
def hud(what, secs=60):
    "workers' card, the base with a full queue, the menu, in the running match"
    back.focus(W); key('i'); time.sleep(.6); pic(what + '-worker'); key('u'); time.sleep(.6); pic(what + '-worker-builds'); key('Escape'); time.sleep(.3)
    key('i', 'ctrl'); time.sleep(.3); click(*spot(-230, 0), b=3); time.sleep(1); pic(what + '-mining'); time.sleep(secs)
    click(*spot(-130, 14)); time.sleep(.5)
    for _ in range(5): key('q'); time.sleep(.25)
    time.sleep(.7); pic(what + '-queue'); desk(what + '-queue'); click(frame()[2] - 35, 12); time.sleep(1.5); pic(what + '-menu')
def surrender(what):
    "the menu is open"
    im = pic(); g = [g for g in golds(im) if abs(g[0] - im.width // 2) < 40 and g[2] > 120]; say('Keep playing stands at', g)
    if not g: return
    x, y = g[0][:2]; d = 38 if im.height >= 600 else 29; click(x, y - d); time.sleep(1.2); pic(what + '-sure'); click(x, y); time.sleep(5); pic(what + '-result')
# ---- the parts
def native():
    "the screen as the runner has it"
    visible(); start('join', 'native'); join('native'); quit_(); start('computer', 'native'); pic('native-setup'); zooms('native'); begin('native'); geo('native match'); desk('native-match'); fullscreen('native-match'); quit_()
def size(w, h, least=True, secs=60):
    n = f'{w}x{h}'
    if not mode(w, h): return
    start('join', n); join(n); quit_(); start('computer', n); pic(n + '-setup'); zooms(n); pic(n + '-setup-restored'); begin(n); geo(n + ' match'); desk(n + '-match'); fullscreen(n + '-restored')
    if least: corner(400, 300, n); desk(n + '-least'); hud(n + '-least', secs); key('Escape'); time.sleep(.5); fullscreen(n + '-least'); pic(n + '-least-after-full'); say('asked through accessibility', W.resize(400, 272)); time.sleep(1); geo(n + ' asked for 400x300'); click(frame()[2] - 35, 12); time.sleep(1.2); surrender(n + '-least')
    quit_()
    if w < 1600: start('computer', n + '-zoomed'); begin(n + ' zoomed'); desk(n + '-zoomed-match'); pic(n + '-zoomed-match'); fullscreen(n + '-zoomed'); quit_()
def ends(what):
    key('q', 'cmd'); e = time.time() + 8
    while time.time() < e and pid(): time.sleep(.2)
    say('CMD+Q', what, '-> the game', 'STILL RUNS' if pid() else 'has ended'); return not pid()
def quits(w, h):
    "which of the two holds Cmd+Q back: full screen before, or the system's menu under a pointer on the green button"
    if not mode(w, h): return
    for case in ('hover', 'full-away', 'full-stays', 'full-away'):
        n = f'{w}x{h}-{case}'; start('computer', n); begin(n)
        if case == 'hover': f = frame(); at(f[0] + 200, f[1] + 200); time.sleep(.5); at(f[0] + 60, f[1] + 14); time.sleep(3)
        else: green(); time.sleep(3); leave_full(n)
        if case == 'full-away': at(w // 2, h // 2); time.sleep(2)
        desk(n + '-before-keys'); key('i'); time.sleep(1); desk(n + '-after-I')
        if not ends(n): desk(n + '-after-cmd-q'); at(w // 2, h // 2); time.sleep(2); desk(n + '-pointer-away'); ends(n + ', pointer moved away, no click')
        if pid(): click(w // 2, 150); ends(n + ', after a click')
        if pid(): os.kill(pid(), 9)
        time.sleep(1); sh('killall', 'Terminal', quiet=True); time.sleep(2)
PARTS = dict(q720=lambda: quits(1280, 720), q900=lambda: quits(1600, 900), native=native, fit=lambda: size(1600, 900), s720=lambda: size(1280, 720), s540=lambda: size(960, 540), s576=lambda: size(1024, 576), s600=lambda: size(800, 600, False))
machine()
for n in (sys.argv[3].split(',') if len(sys.argv) > 3 else ('fit', 's720', 's576', 's540')):
    say('PART', n)
    try: PARTS[n]()
    except Exception: say('ERROR', traceback.format_exc()); desk('x-error')
    if pid(): os.kill(pid(), 9); time.sleep(1)
(OUT / 'player-logs').mkdir(exist_ok=True); [sh('cp', x, OUT / 'player-logs', quiet=True) for x in CONF.glob('*')]; say('end'); os._exit(0)
