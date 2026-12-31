"""Stands between guest and host on 127.0.0.1 and counts the ticks each side has sent its turns for. It changes no datagram."""
import socket, threading, time
class Side:
    "one direction: joins the stream of turns (crates/lockstep/src/stream.rs), counts empty turns and checksums"
    def __init__(s): s.got = 0; s.buf = b''; s.turns = 0; s.sums = 0; s.other = 0; s.grams = 0; s.countdowns = 0; s.paused = 0; s.first = None; s.ready = None; s.last = None; s.gaps = []; s.kept = []
    def update(s, d):
        now = time.time(); s.grams += 1
        if s.last and now - s.last > 2: s.gaps.append((s.last, now))
        s.last = now
        if len(d) > 32: s.kept = s.kept[-2000:] + [(now, d.hex())]
        if d[:2] != b'SL' or d[4] != 4: return
        p = [5]
        def b(): p[0] += 1; return d[p[0] - 1]
        def u():
            v = k = 0
            while True:
                x = b(); v |= (x & 127) << k; k += 7
                if x < 128: return v
        u(); u(); s.paused = b(); s.countdowns = b()
        if b(): u()
        if b(): return              # a goodbye: the match is over
        b(); at = u(); chunk = d[p[0]:-8]
        if at <= s.got and at + len(chunk) > s.got:
            s.buf += chunk[s.got - at:]; s.got = at + len(chunk); s.cut()
    def cut(s):
        while s.buf:
            if s.buf[0] == 0: s.turns += 1; s.buf = s.buf[1:]; s.first = s.first or time.time()
            elif s.buf[0] == 255:
                if len(s.buf) < 9: return
                s.sums += 1; s.ready = s.ready or time.time(); s.buf = s.buf[9:]      # the first checksum: this side's world is built and shown
            else: s.other += len(s.buf); s.buf = b''      # a turn with orders: not read, the count is only a lower bound from here
class Tap:
    def __init__(s, listen, host, out, j=None, h=None):
        s.sources = {}; s.cut = False; f = lambda a: socket.AF_INET6 if ':' in a[0] else socket.AF_INET
        s.j = Side(); s.h = Side(); s.host = host; s.guest = None; s.stop = False
        s.a = socket.socket(f(listen), socket.SOCK_DGRAM); s.a.bind(listen)
        s.b = socket.socket(f(host), socket.SOCK_DGRAM); s.b.bind(('::1' if ':' in host[0] else '127.0.0.1', 0))
        for k in (s.a, s.b):
            if hasattr(socket, 'SIO_UDP_CONNRESET'): k.ioctl(socket.SIO_UDP_CONNRESET, False)
        threading.Thread(target=s.run, args=(s.a,), daemon=True).start(); threading.Thread(target=s.run, args=(s.b,), daemon=True).start()
        s.raw = open(str(out).replace('.csv', '-raw.csv'), 'w'); s.raw.write('time,side,kind,bytes\n')
        threading.Thread(target=s.note, args=(open(out, 'w'),), daemon=True).start()
    def run(s, k):
        while not s.stop:
            try: d, who = k.recvfrom(2048)
            except OSError: time.sleep(.01); continue
            if s.cut: continue
            if k is s.b: s.sources[who[0]] = s.sources.get(who[0], 0) + 1
            try:
                s.raw.write('%.3f,%s,%d,%d\n' % (time.time(), 'j' if k is s.a else 'h', d[4] if len(d) > 4 else -1, len(d)))
                if k is s.a: s.guest = who; s.b.sendto(d, s.host); s.j.update(d)
                elif s.guest: s.a.sendto(d, s.guest); s.h.update(d)
            except (OSError, IndexError) as x: print('tap', repr(x), flush=True)
    def note(s, f):
        f.write('utc,turns_h,turns_j,datagrams_h,datagrams_j,countdowns_h,countdowns_j,unread_h,unread_j\n')
        while not s.stop:
            f.write(time.strftime('%H:%M:%S', time.gmtime()) + ',%d,%d,%d,%d,%d,%d,%d,%d\n' % (s.h.turns, s.j.turns, s.h.grams, s.j.grams, s.h.countdowns, s.j.countdowns, s.h.other, s.j.other)); f.flush(); time.sleep(1)
    def now(s): return dict(t=time.time(), h=s.h.turns, j=s.j.turns, gh=s.h.grams, gj=s.j.grams, c=s.h.countdowns + s.j.countdowns, x=s.h.other + s.j.other)
