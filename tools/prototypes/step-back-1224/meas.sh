#!/bin/bash
# meas.sh <variant>...: every measure of a variant into <variant>/M.txt
cd ~/scratch/step-back-1224; P=/home/spacescuffle/space-scuffle/.claude/worktrees/step-back-1224/tools/prototypes
for V in "$@"; do (
 { python3 $P/movement-step-back/metrics.py $V=$V small25,large25,twoturn,stop,rally,rowback,cross,ring_short,ring_long,melee_open,ramp_top,ramp_mouth 2>&1
   python3 $P/places-step-back/mv.py $V stop 44 32; python3 $P/places-step-back/mv.py $V rowback 40 32
   python3 $P/places-step-back/kite.py $V
   python3 ramp.py $V
 } > $V/M.txt 2>&1 ) &
done; wait
