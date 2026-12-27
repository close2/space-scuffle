"""Plays the real client through mouse and key events, reading only the screen. PID, SIDE and SLOW (factor on every wait) come from the environment."""
import os, sys, time
import numpy as np
from PIL import Image
import back, ocr
K = float(os.environ.get('SLOW', '1')); SIDE = os.environ.get('SIDE', 'h'); OUT = os.environ.get('OUT', '.')
w = back.Win(int(os.environ['PID']))
if os.environ.get('WID') and back.OS != 'mac': w.h = int(os.environ['WID']) if back.OS == 'win' else os.environ['WID']
else: w.find()
def W(s): time.sleep(s * K)
def note(*a): open(f'{OUT}/events-{SIDE}.log', 'a').write('%.2f %s\n' % (time.time(), ' '.join(map(str, a))))
def grab(): return w.shot()
_lt = [None]; count = [0]
def st():
    z = ocr.read(grab())
    if z['ok'] and z['t'] != _lt[0]:
        _lt[0] = z['t']; note('CLOCK %d m%d g%d s%s/%d idle%d actions%d' % (z['t'], z['m'], z['g'], z['s'], z['cap'], z['idle'], count[0]))
    return z
def key(k, h=.07, a=.09): count[0] += 1; w.key(k, 1); W(h); w.key(k, 0); W(a)
def mod(m, k): w.key(m, 1); W(.06); key(k); w.key(m, 0); W(.08)
def ck(k): mod('ctrl', k)
def sk(k): mod('shift', k)
def btn(x, y, b=1, g=.12): count[0] += 1; w.move(x, y); W(g); w.button(b, 1); W(.07); w.button(b, 0); W(.12)
def cl(x, y): btn(x, y, 1)
def rc(x, y): btn(x, y, 3)
def mcl(m, x, y, b=1): w.key(m, 1); W(.06); btn(x, y, b); w.key(m, 0); W(.08)
def scl(x, y): mcl('shift', x, y)
def drag(x, y, x2, y2):
    count[0] += 1; w.move(x, y); W(.12); w.button(1, 1); W(.1); w.move((x + x2) // 2, (y + y2) // 2); W(.1); w.move(x2, y2); W(.12); w.button(1, 0); W(.15)
