#!/bin/bash
# run.sh <mode: P|K|...> [scene...]: 20 runs a scene into ~/scratch/ring-places/<mode>/, at most 8 processes
M=$1; shift; cd ~/scratch/ring-places; mkdir -p $M
W=/home/spacescuffle/space-scuffle/.claude/worktrees/ring-places; B=${BIN:-/home/spacescuffle/cargo-target/ring-places/release/motion_sim}
S=${@:-ring_short ring_long ring_deaths ring_move melee_open melee_corridor stop cross small25}
printf '%s\n' $S | RP=$M nice -n 19 xargs -P8 -I{} sh -c "RP=$M $B $W/assets /home/spacescuffle/scratch/motion-look-2/scenes $M 20 {} > $M/{}.log 2> $M/{}.err"
grep -h "DIAG\|panicked" $M/*.log $M/*.err | head -5
