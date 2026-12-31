"udp.py listen IP PORT | udp.py ask IP PORT : does a datagram go there and an answer come back?"
import socket, sys, time
k = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); how, ip, port = sys.argv[1], sys.argv[2], int(sys.argv[3]); k.settimeout(40 if how == 'listen' else 1)
if how == 'listen':
    k.bind((ip, port)); print('listening', flush=True)
    try: d, who = k.recvfrom(2048); print('heard', len(d), 'bytes', flush=True); [k.sendto(d, who) for _ in range(3)]
    except socket.timeout: print('heard nothing')
else:
    for n in range(8):
        k.sendto(b'x' * 1200, (ip, port)); t = time.time()
        try: d, _ = k.recvfrom(2048); print('answer after try', n + 1, '%.1f ms' % ((time.time() - t) * 1000)); sys.exit(0)
        except (socket.timeout, ConnectionError) as x: time.sleep(.5)
    print('no answer'); sys.exit(1)
