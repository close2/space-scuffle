#!/bin/bash
# run.sh <variant> [scene...]: RUNS (20) runs a scene into ~/scratch/group-places/<variant>/ with the binary motion_sim-<variant>.
V=$1; shift; cd ~/scratch/group-places; mkdir -p $V
A=${ASSETS:-${REPO:-$HOME/space-scuffle/.claude/worktrees/group-places}/assets}
S=${@:-gp_plain gp_matriarch gp_many_plain gp_many gp_two gp_three gp_wall gp_wall_plain gp_hall gp_join gp_join_plain}
printf '%s\n' $S | nice -n 10 xargs -P${PAR:-6} -I{} sh -c "GP=$V ${BIN:-./motion_sim-p} $A $PWD/scenes $V ${RUNS:-20} {} > $V/{}.log 2> $V/{}.err"
grep -h "DIAG\|panicked" $V/*.log $V/*.err | cut -c1-200 | head -5
