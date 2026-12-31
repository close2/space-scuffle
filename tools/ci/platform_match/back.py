"""Mouse, keys and pictures of one window of the game, on Windows, macOS and X11. Coordinates are those of its 1280x720 picture."""
import ctypes, os, subprocess as sp, sys, time
from PIL import Image
OS = 'win' if sys.platform == 'win32' else 'mac' if sys.platform == 'darwin' else 'x11'
SIZE = (1280, 720)
if OS == 'win':
    from ctypes import wintypes as wt
    from PIL import ImageGrab
    u = ctypes.windll.user32
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
    u.SystemParametersInfoW(0x2001, 0, None, 0)      # no lock on who may take the foreground
    for f in ('SetWindowPos', 'SetForegroundWindow', 'ClientToScreen', 'GetClientRect', 'IsWindowVisible', 'GetWindowThreadProcessId', 'BringWindowToTop', 'IsIconic', 'ShowWindow'):
        getattr(u, f).argtypes = {'SetWindowPos': [wt.HWND, wt.HWND] + [ctypes.c_int] * 4 + [wt.UINT], 'ShowWindow': [wt.HWND, ctypes.c_int], 'ClientToScreen': [wt.HWND, ctypes.c_void_p],
            'GetClientRect': [wt.HWND, ctypes.c_void_p], 'GetWindowThreadProcessId': [wt.HWND, ctypes.c_void_p]}.get(f, [wt.HWND])
    u.GetForegroundWindow.restype = wt.HWND
    VK = dict(ctrl=0x11, shift=0x10, alt=0x12, Escape=0x1B, BackSpace=8, Return=13, space=32, **{f'F{i}': 0x6F + i for i in range(1, 13)})
    def screen(): return u.GetSystemMetrics(0), u.GetSystemMetrics(1)
    class Win:
        def __init__(s, pid): s.pid = pid; s.h = None
        def find(s):
            out = []
            @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
            def each(h, _):
                p = wt.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(p)); r = wt.RECT(); u.GetClientRect(h, ctypes.byref(r))
                if p.value == s.pid and u.IsWindowVisible(h) and r.right > 300 and r.bottom > 200: out.append(h)
                return True
            u.EnumWindows(each, 0); s.h = out[0] if out else None; return s.h
        def place(s, x, y): u.SetWindowPos(s.h, None, x, y, 0, 0, 0x5)
        def size(s): r = wt.RECT(); u.GetClientRect(s.h, ctypes.byref(r)); return r.right, r.bottom
        def org(s): p = wt.POINT(0, 0); u.ClientToScreen(s.h, ctypes.byref(p)); return p.x, p.y
        def active(s): return u.GetForegroundWindow() == s.h
        def iconic(s): return bool(u.IsIconic(s.h))
        def minimise(s): u.ShowWindow(s.h, 6)
        def resize(s, w, h): u.SetWindowPos(s.h, None, 0, 0, w + 16, h + 39, 0x6)
        def raise_(s):
            if s.iconic(): u.ShowWindow(s.h, 9)
            u.BringWindowToTop(s.h); u.SetForegroundWindow(s.h)
        def shot(s): x, y = s.org(); w, h = s.size(); return ImageGrab.grab((x, y, x + w, y + h), all_screens=True)
        def move(s, x, y): a, b = s.org(); u.SetCursorPos(a + int(x), b + int(y))
        def button(s, b, down): u.mouse_event({(1, 1): 2, (1, 0): 4, (3, 1): 8, (3, 0): 16}[b, int(down)], 0, 0, 0, 0)
        def key(s, k, down):
            v = VK.get(k) or u.VkKeyScanW(ctypes.c_wchar(k)) & 0xFF
            u.keybd_event(v, u.MapVirtualKeyW(v, 0), 0 if down else 2, 0)
elif OS == 'mac':
    import Quartz as Q
    KC = dict(zip('asdfhgzxcv', range(10)), b=11, q=12, w=13, e=14, r=15, y=16, t=17, o=31, u=32, i=34, p=35, l=37, j=38, k=40, n=45, m=46, ctrl=59, shift=56, alt=58,
              Escape=53, cmd=55, Tab=48, Left=123, Right=124, Down=125, Up=126, comma=43, period=47, BackSpace=51, Return=36, space=49, F1=122, F2=120, F3=99, F4=118, F5=96, F6=97, F7=98, F8=100, F9=101, F10=109,
              **{'1': 18, '2': 19, '3': 20, '4': 21, '5': 23, '6': 22, '7': 26, '8': 28, '9': 25, '0': 29})
    PLAIN = 'PLAIN_F' in os.environ      # as no keyboard sends them: the system then leaves Ctrl+F1 to F4 to the game
    FN = {99, 118, 96, 97, 98, 100, 101, 109, 122, 120, 123, 124, 125, 126}
    MODS = dict(cmd=Q.kCGEventFlagMaskCommand, ctrl=Q.kCGEventFlagMaskControl, shift=Q.kCGEventFlagMaskShift, alt=Q.kCGEventFlagMaskAlternate)
    def screen(): b = Q.CGDisplayBounds(Q.CGMainDisplayID()); return int(b.size.width), int(b.size.height)
    def widen():
        "a display mode that holds the game's window, for as long as this program runs"
        d = Q.CGMainDisplayID(); ms = [(Q.CGDisplayModeGetWidth(m), Q.CGDisplayModeGetHeight(m), Q.CGDisplayModeGetPixelWidth(m), m) for m in Q.CGDisplayCopyAllDisplayModes(d, {Q.kCGDisplayShowDuplicateLowResolutionModes: True}) or []]
        print('modes', sorted({m[:3] for m in ms}), flush=True)
        fit = sorted((m for m in ms if m[0] >= 1400 and m[1] >= 860), key=lambda m: (m[2] != m[0], abs(m[0] - 1920), abs(m[1] - 1080)))
        if fit: print('mode', fit[0][:3], 'error', Q.CGDisplaySetDisplayMode(d, fit[0][3], None), flush=True); time.sleep(3)
    def osa(t, to=20):
        try: r = sp.run(['osascript', '-e', t], capture_output=True, text=True, timeout=to); return (r.stdout + r.stderr).strip()
        except sp.TimeoutExpired: return 'osascript: no answer'
    class Win:
        held = 0; at = (0, 0); down = None
        def __init__(s, pid): s.pid = pid; s.h = None; s.b = None
        def info(s):
            best = None
            for w in Q.CGWindowListCopyWindowInfo(Q.kCGWindowListOptionAll, 0) or []:
                b = w.get('kCGWindowBounds', {})
                if w.get('kCGWindowOwnerPID') == s.pid and b.get('Width', 0) > 300 and b.get('Height', 0) > 200 and w.get('kCGWindowLayer') == 0:
                    if best is None or b['Width'] * b['Height'] > best['kCGWindowBounds']['Width'] * best['kCGWindowBounds']['Height']: best = w
            return best
        def find(s): w = s.info(); s.h = w and w['kCGWindowNumber']; s.b = w and w['kCGWindowBounds']; return s.h
        def place(s, x, y): return osa(f'tell application "System Events" to set position of window 1 of (first process whose unix id is {s.pid}) to {{{x}, {y}}}')
        def size(s): return int(s.b['Width']), int(s.b['Height'])
        def org(s): s.find(); return int(s.b['X']), int(s.b['Y'] + s.b['Height'] - SIZE[1])
        def active(s):
            for w in Q.CGWindowListCopyWindowInfo(Q.kCGWindowListOptionOnScreenOnly, 0) or []:
                if w.get('kCGWindowLayer') == 0: return w.get('kCGWindowOwnerPID') == s.pid
        def iconic(s): return s.ax('get value of attribute "AXMinimized"') == 'true'
        def ax(s, what): return osa(f'tell application "System Events" to {what} of window 1 of (first process whose unix id is {s.pid})')
        def minimise(s): return osa(f'tell application "System Events" to set value of attribute "AXMinimized" of window 1 of (first process whose unix id is {s.pid}) to true')
        def resize(s, w, h): return osa(f'tell application "System Events" to set size of window 1 of (first process whose unix id is {s.pid}) to {{{w}, {h + 28}}}')
        def raise_(s):
            if s.iconic(): osa(f'tell application "System Events" to set value of attribute "AXMinimized" of window 1 of (first process whose unix id is {s.pid}) to false')
            r = osa(f'tell application "System Events" to set frontmost of (first process whose unix id is {s.pid}) to true')
            if r: print('raise:', r, flush=True)
        def shot(s):
            f = f'/tmp/shot-{os.getpid()}.png'; r = sp.run(['screencapture', '-x', '-o', f'-l{s.h}', f], capture_output=True, text=True)
            if not os.path.exists(f): raise OSError('screencapture: ' + r.stderr)
            im = Image.open(f).convert('RGB'); os.remove(f); w = s.b['Width']; k = im.width / w
            if k != 1: im = im.resize((int(w), round(im.height / k)))
            return im.crop((0, im.height - SIZE[1], SIZE[0], im.height))
        def post(s, e, more=0): Q.CGEventSetFlags(e, s.held | more); Q.CGEventPost(Q.kCGHIDEventTap, e)
        def mouse(s, t, b): s.post(Q.CGEventCreateMouseEvent(None, t, s.at, b))
        def move(s, x, y):
            a, b = s.org(); s.at = (a + int(x), b + int(y))
            s.mouse(Q.kCGEventMouseMoved if s.down is None else Q.kCGEventLeftMouseDragged if s.down == 1 else Q.kCGEventRightMouseDragged, 0)
        def button(s, b, down):
            s.down = b if down else None
            s.mouse({(1, 1): Q.kCGEventLeftMouseDown, (1, 0): Q.kCGEventLeftMouseUp, (3, 1): Q.kCGEventRightMouseDown, (3, 0): Q.kCGEventRightMouseUp}[b, int(down)], 0 if b == 1 else 1)
        def key(s, k, down):
            if k in MODS: s.held = s.held | MODS[k] if down else s.held & ~MODS[k]
            s.post(Q.CGEventCreateKeyboardEvent(None, KC[k], bool(down)), Q.kCGEventFlagMaskSecondaryFn if KC[k] in FN and not PLAIN else 0)
else:
    import numpy as np
    def xd(*a): return sp.run(['xdotool', *map(str, a)], capture_output=True, text=True).stdout.split()
    def screen(): return tuple(map(int, xd('getdisplaygeometry')))
    class Win:
        def __init__(s, pid): s.pid = pid; s.h = None
        def find(s): w = xd('search', '--onlyvisible', '--pid', s.pid); s.h = w[-1] if w else None; return s.h
        def geo(s): return dict(l.split('=') for l in xd('getwindowgeometry', '--shell', s.h) if '=' in l)
        def place(s, x, y): xd('windowmove', s.h, x, y)
        def size(s): g = s.geo(); return int(g['WIDTH']), int(g['HEIGHT'])
        def org(s):
            t = sp.run(['xwininfo', '-id', s.h], capture_output=True, text=True).stdout
            return tuple(int(l.split()[-1]) for l in t.splitlines() if 'Absolute upper-left' in l)
        def active(s): return xd('getactivewindow') == [s.h]
        def iconic(s): return 'Iconic' in sp.run(['xprop', '-id', s.h, 'WM_STATE'], capture_output=True, text=True).stdout
        def minimise(s): xd('windowminimize', s.h)
        def resize(s, w, h): xd('windowsize', s.h, w, h)
        def raise_(s): xd('windowactivate', s.h)
        def shot(s):
            r = sp.run(['xwd', '-root', '-silent'], capture_output=True).stdout; h = np.frombuffer(r[:100], '>u4'); n = h[0] + 12 * h[19]; w, ht, b = h[4], h[5], h[12]
            x, y = s.org(); a = np.frombuffer(r[n:n + b * ht], np.uint8).reshape(ht, b)[:, :w * 4].reshape(ht, w, 4)
            return Image.fromarray(a[y:y + 720, x:x + 1280, 2::-1].copy())
        def move(s, x, y): xd('mousemove', '--window', s.h, int(x), int(y))
        def button(s, b, down): xd('mousedown' if down else 'mouseup', b)
        def key(s, k, down): xd('keydown' if down else 'keyup', k)
def focus(w, tries=6):
    "the window to the front, by the system's means, else by a click on a piece of its title bar"
    back = w.iconic()
    for i in range(tries):
        if w.active() and not w.iconic(): break
        w.raise_(); time.sleep(.25 * (i + 1))
    if back: time.sleep(float(os.environ.get('SETTLE', '3')))
    return w.active()
