"""Scaling of the screen on Windows: reads it, sets it, and says what a tiny window of our own is told. dpi.py probe TAG | dpi.py set PERCENT"""
import ctypes as c, sys, time
from ctypes import wintypes as wt
u = c.WinDLL('user32', use_last_error=True); u.SetProcessDpiAwarenessContext.argtypes = [c.c_void_p]; u.SetProcessDpiAwarenessContext(c.c_void_p(-4))
STEPS = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500]
class LUID(c.Structure): _fields_ = [('lo', wt.DWORD), ('hi', wt.LONG)]
class HEAD(c.Structure): _fields_ = [('type', c.c_int), ('size', wt.UINT), ('adapter', LUID), ('id', wt.UINT)]
class GET(c.Structure): _fields_ = [('h', HEAD), ('low', c.c_int), ('cur', c.c_int), ('high', c.c_int)]
class SET(c.Structure): _fields_ = [('h', HEAD), ('rel', c.c_int)]
class MI(c.Structure): _fields_ = [('size', wt.DWORD), ('all', wt.RECT), ('work', wt.RECT), ('flags', wt.DWORD)]
class DM(c.Structure): _fields_ = [('name', wt.WCHAR * 32), ('spec', wt.WORD), ('drv', wt.WORD), ('size', wt.WORD), ('extra', wt.WORD), ('fields', wt.DWORD), ('pos', c.c_byte * 16), ('five', c.c_short * 5), ('form', wt.WCHAR * 32),
    ('logpix', wt.WORD), ('bpp', wt.DWORD), ('w', wt.DWORD), ('h', wt.DWORD), ('dflags', wt.DWORD), ('hz', wt.DWORD), ('rest', wt.DWORD * 8)]
def rect(r): return (r.left, r.top, r.right, r.bottom)
def source():
    n, m = wt.UINT(), wt.UINT(); e = u.GetDisplayConfigBufferSizes(2, c.byref(n), c.byref(m))
    if e: raise OSError(f'GetDisplayConfigBufferSizes {e}')
    p, q = (c.c_byte * (72 * n.value))(), (c.c_byte * (64 * m.value))(); e = u.QueryDisplayConfig(2, c.byref(n), p, c.byref(m), q, None)
    if e or not n.value: raise OSError(f'QueryDisplayConfig {e}, paths {n.value}')
    return LUID.from_buffer_copy(p, 0), wt.UINT.from_buffer_copy(p, 8).value
def scales():
    a, i = source(); g = GET(HEAD(-3, c.sizeof(GET), a, i)); e = u.DisplayConfigGetDeviceInfo(c.byref(g))
    if e: raise OSError(f'get scale {e}')
    return g.low, g.cur, g.high
def scale():
    low, cur, high = scales(); return STEPS[-low + cur], [STEPS[k] for k in range(0, min(len(STEPS), high - low + 1))]
def set_scale(percent):
    low, cur, high = scales(); a, i = source(); s = SET(HEAD(-4, c.sizeof(SET), a, i), STEPS.index(percent) + low); return u.DisplayConfigSetDeviceInfo(c.byref(s))
def modes():
    out = set(); n = 0; d = DM(); d.size = c.sizeof(DM)
    while u.EnumDisplaySettingsW(None, n, c.byref(d)): out.add((d.w, d.h)); n += 1
    return sorted(out)
def monitor():
    u.MonitorFromPoint.restype = c.c_void_p; u.MonitorFromPoint.argtypes = [wt.POINT, wt.DWORD]; u.GetMonitorInfoW.argtypes = [c.c_void_p, c.c_void_p]; h = u.MonitorFromPoint(wt.POINT(0, 0), 1)
    m = MI(c.sizeof(MI)); u.GetMonitorInfoW(h, c.byref(m)); x, y = wt.UINT(), wt.UINT(); c.windll.shcore.GetDpiForMonitor(c.c_void_p(h), 0, c.byref(x), c.byref(y)); return rect(m.all), rect(m.work), x.value
def probe(tag):
    u.CreateWindowExW.restype = wt.HWND; u.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD] + [c.c_int] * 4 + [c.c_void_p] * 4
    for f in ('GetDpiForWindow', 'DestroyWindow', 'UpdateWindow'): getattr(u, f).argtypes = [wt.HWND]
    u.GetWindowRect.argtypes = [wt.HWND, c.c_void_p]
    h = u.CreateWindowExW(0, 'STATIC', 'probe', 0x10CF0000, -2147483648, 0, 300, 200, None, None, None, None); m = wt.MSG(); e = time.time() + 1
    while time.time() < e:
        while u.PeekMessageW(c.byref(m), None, 0, 0, 1): u.TranslateMessage(c.byref(m)); u.DispatchMessageW(c.byref(m))
        time.sleep(.02)
    r = wt.RECT(); u.GetWindowRect(h, c.byref(r)); d = u.GetDpiForWindow(h); a, w, md = monitor()
    print(f'PROBE {tag}: GetDpiForWindow {d}, GetDpiForSystem {u.GetDpiForSystem()}, GetDpiForMonitor {md}; screen {a}, work area {w}; caption {u.GetSystemMetricsForDpi(4, d)} px; default place {rect(r)}', flush=True); u.DestroyWindow(wt.HWND(h))
if __name__ == '__main__':
    if sys.argv[1] == 'probe': probe(sys.argv[2])
    else: print('set', sys.argv[2], 'returned', set_scale(int(sys.argv[2])), flush=True)
