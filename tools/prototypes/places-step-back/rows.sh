#!/bin/bash
# rows.sh <log name>: stutter scenes 1..20 with the caller's env; prints red rows and the total of short step-backs
cd /home/spacescuffle/space-scuffle/.claude/worktrees/places-step-back
export CARGO_BUILD_JOBS=6 CARGO_TARGET_DIR=/home/spacescuffle/cargo-target/places-step-back
nice -n 15 cargo test --release -p sim_fixtures --test zz_trace_tests -- zz_rows --nocapture > ~/scratch/places-step-back/$1.log 2>&1
grep '^ROW\|^TOTAL\|^error' -A3 ~/scratch/places-step-back/$1.log | cut -c1-160
