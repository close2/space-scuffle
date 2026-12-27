"""One side's player. Reads lines: `turn SECONDS`, `do PYTHON`; answers each with `done ...`."""
from dire import *
import g, back, sys, traceback
def main():
    m = None
    for line in sys.stdin:
        verb, _, rest = line.strip().partition(' ')
        ok = True
        try:
            ok = back.focus(g.w); g.w.move(640, 260); W(.25)
            if verb == 'do': exec(rest, globals(), dict(m=m))
            elif verb == 'turn':
                e = time.time() + float(rest)
                if m is None: m = start()
                while time.time() < e:
                    z = st()
                    if z['ok']: m.step(z)
                    W(.05)
        except Exception: g.note('ERROR', traceback.format_exc().replace('\n', ' | '))
        g.w.move(640, 260); W(.15); z = st()
        print('done', 'front' if ok else 'NOT-FRONT', g.count[0], z['t'], z['raw'], flush=True)
main()
