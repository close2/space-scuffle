#!/bin/bash
# go.sh <name> [scene...]: (env PS_MODE etc. from the caller) run the scenes into ./<name> with the current binary
n=$1; shift
cd ~/scratch/places-step-back; rm -rf $n; ./run.sh ${BIN:-./motion_sim} $n ${SRC:-/home/spacescuffle/space-scuffle/.claude/worktrees/places-step-back} "$@"
for s in rowback rowback1; do [ -f $n/$s-0.csv ] && python3 mv.py $n $s 40 32; done
[ -f $n/kite-0.csv ] && python3 kite.py $n
[ -f $n/stop-0.csv ] && python3 mv.py $n stop 44 32
true
