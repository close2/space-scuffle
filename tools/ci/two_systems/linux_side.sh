#!/bin/bash
# linux_side.sh DISPLAY CORES: a virtual screen with a window manager, and the player at it (stdin and stdout are the wire).
here=$(cd "$(dirname "$0")" && pwd); export DISPLAY=:$1
[ -n "$XDG_RUNTIME_DIR" ] || export XDG_RUNTIME_DIR=/tmp/xdg; mkdir -p -m 700 "$XDG_RUNTIME_DIR"; [ -d /tmp/.X11-unix ] || mkdir -m 1777 /tmp/.X11-unix
[ -e /tmp/.X11-unix/X$1 ] && { echo "display $1 is taken" >&2; exit 1; }
Xvfb :$1 -screen 0 1920x1080x24 -nolisten tcp > /dev/null 2>&1 < /dev/null & X=$!; sleep 2; openbox > /dev/null 2>&1 < /dev/null & O=$!; sleep 1
export WGPU_BACKEND=vulkan LP_NUM_THREADS=$2 MESA_VK_WSI_DEBUG=sw SETTLE=1 LANG=C.UTF-8 PYTHONUTF8=1
for f in /usr/share/vulkan/icd.d/lvp_icd*.json; do export VK_ICD_FILENAMES=$f; done
python3 -B "$here/side.py"; r=$?; kill $O $X; exit $r
