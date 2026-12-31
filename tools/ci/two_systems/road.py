"""The road between guest and host: the host is reached at one loopback number at a time, and can move to another. No datagram is changed.
As a home's router does, it lets the host's datagrams through only once the guest has asked at that number, unless `open_` is set."""
import socket, threading, time
from tap4 import Side
class Road:
    def __init__(s, ips, port, host, out):
        s.j = Side(); s.h = Side(); s.host = host; s.guest = None; s.active = ips[0]; s.first = {}; s.knocks = {ip: 0 for ip in ips}; s.moved = time.time(); s.open_ = False
        s.f = open(out, 'w'); s.f.write('time,from,at,kind,bytes,passed\n'); s.ear = {}
        s.b = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.b.bind(('127.0.0.1' if host[0].startswith('127.') else '', 0))
        for ip in ips: s.ear[ip] = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.ear[ip].bind((ip, port))
        for k in (s.b, *s.ear.values()):
            if hasattr(socket, 'SIO_UDP_CONNRESET'): k.ioctl(socket.SIO_UDP_CONNRESET, False)
        for ip, k in s.ear.items(): threading.Thread(target=s.guests, args=(ip, k), daemon=True).start()
        threading.Thread(target=s.hosts, daemon=True).start()
    def go(s, ip): s.active = ip; s.first.pop(ip, None); s.moved = time.time()
    def note(s, who, at, d, ok): s.f.write('%.3f,%s,%s,%d,%d,%d\n' % (time.time(), who, at, d[4] if len(d) > 4 else -1, len(d), ok)); s.f.flush()
    def guests(s, ip, k):
        while True:
            try: d, who = k.recvfrom(2048)
            except OSError: time.sleep(.01); continue
            s.knocks[ip] += 1; ok = ip == s.active; s.note('j', ip, d, ok)
            if not ok: continue
            s.guest = who; s.first.setdefault(ip, time.time())
            try: s.b.sendto(d, s.host); s.j.update(d)
            except (OSError, IndexError) as x: print('road', repr(x), flush=True)
    def hosts(s):
        while True:
            try: d, who = s.b.recvfrom(2048)
            except OSError: time.sleep(.01); continue
            ip = s.active; ok = bool(ip and s.guest and (s.open_ or ip in s.first)); s.note('h', ip, d, ok)
            if not ok: continue
            try: s.ear[ip].sendto(d, s.guest); s.h.update(d)
            except (OSError, IndexError) as x: print('road', repr(x), flush=True)
