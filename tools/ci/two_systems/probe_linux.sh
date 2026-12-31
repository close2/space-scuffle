#!/bin/bash
# Can this Linux draw with software Vulkan on a virtual display?
export DISPLAY=:77 XDG_RUNTIME_DIR=/tmp/xdg; mkdir -p -m 700 $XDG_RUNTIME_DIR /tmp/.X11-unix
Xvfb :77 -screen 0 1920x1080x24 -nolisten tcp > /tmp/xvfb.log 2>&1 & X=$!; sleep 3; xdpyinfo | grep dimensions || cat /tmp/xvfb.log
vulkaninfo --summary 2>&1 | grep -E 'deviceName|driverInfo|apiVersion|ERROR|rror' | head
time timeout 60 vkcube --c 200 --suppress_popups 2>&1 | tail -n 3
timeout 20 vkcube --suppress_popups > /dev/null 2>&1 & sleep 5; xwd -root -silent > /tmp/x.xwd; python3 - <<'P'
import numpy as np; r = open('/tmp/x.xwd', 'rb').read(); h = np.frombuffer(r[:100], '>u4'); a = np.frombuffer(r[h[0] + 12 * h[19]:], np.uint8); print('picture bytes', a.size, 'colours of the first channel', len(np.unique(a[::4])))
P
kill $X
