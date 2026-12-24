#!/bin/bash
cd ~/scratch/step-back-1224; export PAR=4 BIN=$PWD/motion_sim-p
G="small25 large25 twoturn stop rally rowback kite"
X="headon melee_corridor melee_narrow hall_full crowd100 mixed"
ABL= ./run.sh x-base $X
for v in roundfirst noqueue nokeepright noyield nohurry; do ABL=$v ./run.sh x-$v $X; done
for v in nohurry notangent nonudge nocomes nosqueeze nofirst nopast; do ./run.sh roundfirst,$v $G; done
ABL=roundfirst ASSETS=$PWD/assets-norefuse ./run.sh roundfirst,norefuse $G
ABL=roundfirst ASSETS=$PWD/assets-chain1 ./run.sh roundfirst,chain1 $G
./run.sh roundfirst,nohurry,notangent $G
echo COMBO DONE
