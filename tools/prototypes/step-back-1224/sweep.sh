#!/bin/bash
cd ~/scratch/step-back-1224
for v in nogive noback notaken nofirst nocomes nosqueeze nonudge noside nopast notangent nostops noarrived nohurry nocross noyield noqueue nokeepright noarrpush noedge nomost noslide noshadow nopatience nopatarr noshut noring noplenty; do ./run.sh $v; done
for v in chain1 norefuse hullfree quiet1 ahead1; do ABL= ASSETS=$PWD/assets-$v ./run.sh $v; done
echo SWEEP DONE
