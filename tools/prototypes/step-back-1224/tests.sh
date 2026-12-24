#!/bin/bash
# tests.sh: the movement test files under each switch; failing tests per switch into tests-<switch>.txt
cd "${REPO:?set REPO to a scratch worktree with ablate.patch applied}"
export CARGO_TARGET_DIR=$HOME/cargo-target/step-back-1224 CARGO_BUILD_JOBS=6
T="--test cleanroom_intent_tests --test cleanroom_locomotion_tests --test cleanroom_order_scenes_tests --test cleanroom_orders_tests --test cleanroom_blocked_tests --test cleanroom_choke_tests --test cleanroom_headon_tests --test cleanroom_movers_tests --test crowd_behaviour_tests --test crowd_edge_tests --test stutter_step_tests --test follow_order_tests --test cleanroom_live_tests"
for a in base noyield noshut nopatarr nopatience roundfirst nonudge nocomes nokeepright noarrpush nosqueeze; do
  [ $a = base ] && x= || x=$a
  ABL=$x nice -n 15 cargo test -p sim_core $T --no-fail-fast -- --test-threads=6 > ~/scratch/step-back-1224/tests-$a.log 2>&1
  grep -E "^test .* FAILED|^test result|error(\[|:)" ~/scratch/step-back-1224/tests-$a.log | grep -v "^test result: ok" > ~/scratch/step-back-1224/tests-$a.txt
done
echo TESTS DONE
