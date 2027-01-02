"""Takes the upper edge of the screen from the work area, as a task bar at the top does: a registered app bar of our own. topbar.py PIXELS SECONDS"""
import ctypes as c, sys, time
from ctypes import wintypes as wt
import dpi
u, px, e = dpi.u, int(sys.argv[1]), time.time() + float(sys.argv[2])
class AB(c.Structure): _fields_ = [('size', wt.DWORD), ('h', wt.HWND), ('msg', wt.UINT), ('edge', wt.UINT), ('rc', wt.RECT), ('lp', wt.LPARAM)]
f = c.windll.shell32.SHAppBarMessage; f.argtypes = [wt.DWORD, c.c_void_p]; f.restype = c.c_size_t
b = AB(c.sizeof(AB))
if not px: f(10, c.byref(AB(c.sizeof(AB), None, 0, 0, wt.RECT(), 2))); sys.exit()
f(10, c.byref(AB(c.sizeof(AB), None, 0, 0, wt.RECT(), 1)))      # the system's own bar hides itself
u.CreateWindowExW.restype = wt.HWND; u.CreateWindowExW.argtypes = [wt.DWORD, wt.LPCWSTR, wt.LPCWSTR, wt.DWORD] + [c.c_int] * 4 + [c.c_void_p] * 4
w = u.GetSystemMetrics(0); h = u.CreateWindowExW(0x08000088, 'STATIC', 'top bar', 0x90000000, 0, 0, w, px, None, None, None, None)
b.h = h; b.msg = 0x8001; f(0, c.byref(b)); b.edge = 1; b.rc = wt.RECT(0, 0, w, px); f(2, c.byref(b)); f(3, c.byref(b)); print('bar', dpi.rect(b.rc), flush=True)
m = wt.MSG()
while time.time() < e:
    while u.PeekMessageW(c.byref(m), None, 0, 0, 1): u.TranslateMessage(c.byref(m)); u.DispatchMessageW(c.byref(m))
    time.sleep(.02)
f(1, c.byref(b)); f(10, c.byref(AB(c.sizeof(AB), None, 0, 0, wt.RECT(), 2)))
