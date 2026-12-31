"""The words a console window holds, as a player reads them. readcon.py PID"""
import ctypes as c, sys
from ctypes import wintypes as wt
k = c.WinDLL('kernel32', use_last_error=True)
class XY(c.Structure): _fields_ = [('X', c.c_short), ('Y', c.c_short)]
class Rect(c.Structure): _fields_ = [(n, c.c_short) for n in 'ltrb']
class Info(c.Structure): _fields_ = [('size', XY), ('cursor', XY), ('attr', wt.WORD), ('window', Rect), ('most', XY)]
k.CreateFileW.restype = c.c_void_p; k.CreateFileW.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, c.c_void_p, wt.DWORD, wt.DWORD, c.c_void_p]
k.GetConsoleScreenBufferInfo.argtypes = [c.c_void_p, c.c_void_p]
k.ReadConsoleOutputCharacterW.argtypes = [c.c_void_p, wt.LPWSTR, wt.DWORD, XY, c.c_void_p]
k.FreeConsole()
if not k.AttachConsole(int(sys.argv[1])): sys.exit('no console: %d' % c.get_last_error())
h = k.CreateFileW('CONOUT$', 0xC0000000, 3, None, 3, 0, None); i = Info(); k.GetConsoleScreenBufferInfo(h, c.byref(i))
text, n = '', wt.DWORD()
for y in range(i.cursor.Y + 1):
    b = c.create_unicode_buffer(i.size.X + 1); k.ReadConsoleOutputCharacterW(h, b, i.size.X, XY(0, y), c.byref(n)); row = b[:n.value]
    text += row if row and row[-1] != ' ' else row.rstrip() + '\n'      # a full row goes on in the next one
sys.stdout.buffer.write(text.encode('utf-8'))
