#!/bin/bash
# What the Linux game and its player at the screen need, inside WSL (root).
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release; echo "$PRETTY_NAME, kernel $(uname -r), $(nproc) cores, $(free -m | awk '/Mem/{print $2}') MB"
apt-get update -qq && apt-get install -y -qq --no-install-recommends xvfb openbox xdotool x11-utils x11-apps mesa-vulkan-drivers vulkan-tools libvulkan1 \
  python3 python3-numpy python3-pil python3-psutil iproute2 procps unzip ca-certificates libasound2t64 libudev1 libwayland-client0 libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2 \
  libxkbcommon0 libxkbcommon-x11-0 xkb-data libxcb1 fontconfig > /tmp/apt.log 2>&1; r=$?; tail -n 3 /tmp/apt.log; echo "apt: $r"; exit $r
