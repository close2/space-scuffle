#!/bin/bash
# run.sh <binary> <outdir> <assets worktree> [scene...]: 20 runs per scene, 6 processes; rally also to t2000 in <outdir>/long
B=$1; O=$2; W=$3; shift 3; mkdir -p $O/long
S=${@:-stop rally small25 twoturn large25 cross long ring_short ring_long melee_open headon}
export B O W
printf '%s\n' $S | nice -n 19 xargs -P6 -I{} sh -c 'if [ {} = long ]; then TICKS=2000 $B $W/assets /home/spacescuffle/scratch/places-step-back/scenes $O/long 20 rally > $O/long.log 2>&1; else $B $W/assets /home/spacescuffle/scratch/places-step-back/scenes $O 20 {} > $O/{}.log 2>&1; fi'
grep -h "DIAG\|panicked" $O/*.log | head -5
python3 $(dirname $0)/rest.py $O
