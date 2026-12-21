# Q0253: Restate the heal-and-repair throughput bar S-4 as an instruction-count bar?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** keep S-4 as the wall-clock bar (branch median ticks/s no more than 2 % below base on any of the 14
  throughput scenarios) and re-run it at a quiet hour; `heal-build` is not landed on the wall-clock bar until that run passes.

## Question

Plan `docs/plans/2026-12-16-heal-and-repair.md` S-4 says: if the throughput benchmark loses more than 2 % on any scenario, stop and
profile the autocast scan. It was applied unchanged three times and failed each time on a shared, loaded VM:

- first A/B, single runs: -6.1 % and -4.4 %;
- BENCH2, five alternating rounds: 4 of 14 scenarios below -2 % (loads 22 to 189);
- BENCH3, five alternating rounds: 9 of 14 below -2 % (loads 18 to 154), including 256x256 with 0 units, where the branch has
  nothing to scan; the larva row at the same time is +25.9 %.

The profile S-4 asks for was done with callgrind (evidence §3.1 of `docs/evidence/2026-12-16-heal-and-repair.md` on branch `heal-build`, not yet on `main`; §3.2 has the BENCH3 table): the branch adds +0.07 % to +0.13 % instructions per tick on six
rows, with no O(N²) work, no allocation and no repair cost; the heal code is about 9 k Ir per tick at 400 units. Nothing is left to fix.
The wall-clock bar cannot separate a 0.1 % cost from host noise of ±20 % while another agent shares the machine.

Options:

1. **Keep the wall-clock bar** and re-run at a quiet hour (the default). Honest to the pre-registered rule, but it depends on a
   quiet host that this VM rarely has.
2. **Restate S-4 as an instruction-count bar** for this plan and later ones: per tick, callgrind Ir of the branch no more than 2 %
   above base on the scenarios, with the wall-clock run kept as the charter floor (25 ticks/s) check. Deterministic and load-free;
   the heal branch passes it (+0.13 % worst). Recommended if the owner wants to land without waiting for a quiet host.

## Answer


(2) Restate S-4 as an instruction-count bar for this plan and later ones: per tick, callgrind Ir of the branch no more than 2 % above base on the scenarios, with the wall-clock run kept as the charter-floor (25 ticks/s) check. Agreed (2026-12-20).

## Resolution

Answered 2026-12-20: option (2), S-4 restated as an instruction-count bar (callgrind `Ir` per tick of the branch no more than 2 % above
base, wall-clock run kept as the 25 ticks/s charter-floor check). Applied on branch `heal-build`: plan
`docs/plans/2026-12-16-heal-and-repair.md` §9 S-4 and Amendment 2 (which also says later plans state their speed bars as `Ir` bars), and
evidence `docs/evidence/2026-12-16-heal-and-repair.md` §3.3 with all 14 scenarios: worst change +0.21 %, S-4 PASS; lowest branch
median 43 ticks/s. Moved to `closed/` with the commit that carries this line.

