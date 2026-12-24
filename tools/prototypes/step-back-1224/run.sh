#!/bin/bash
# run.sh <variant> [scene...]: 20 runs a scene into ~/scratch/step-back-1224/<variant>/, 8 processes.
# The variant name is the ABL switch list (comma separated; "base" = none); ASSETS overrides the assets directory (tunables).
V=$1; shift; cd ~/scratch/step-back-1224; mkdir -p $V
B=${BIN:-$PWD/motion_sim}; A=${ASSETS:-/home/spacescuffle/space-scuffle/.claude/worktrees/step-back-1224/assets}
S=${@:-small25 large25 stop rally rowback twoturn cross ring_short ring_long melee_open kite ramp_top ramp_mouth}
[ $V = base ] && X= || X=${ABL-$V}
printf '%s\n' $S | ABL=$X nice -n 15 xargs -P${PAR:-5} -I{} sh -c "$B $A $PWD/scenes $V ${RUNS:-20} {} > $V/{}.log 2> $V/{}.err"
grep -h "DIAG\|panicked" $V/*.log $V/*.err | cut -c1-200 | head -5
