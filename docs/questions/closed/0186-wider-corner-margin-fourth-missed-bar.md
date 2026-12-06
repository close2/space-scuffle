# Q0186: `D-H8` missed a fourth bar: one extended scene where two friends overlap more while moving. Ship it anyway?

- **Asked:** 2026-12-06 (plan `2026-11-28-unified-crowd-horizon` §24.14; evidence §10.34; follows Q0184 (b))
- **Blocking:** no, but Amendment 25's two follow-up trials (§29, straight-wall pushing and corner-cutting) are
  planned on top of `D-H8` and wait for this answer.
- **Default until answered:** (b). `D-H8` stays withheld, B-300 stays open, and the two follow-up trials wait.

## Question

In Q0184 you chose (b): ship `D-H8`, the wider route margin round open corners, accepting the three bars its trial
missed. We built it to production quality. On today's code it reproduces the trial exactly: showcase exact wall
touches 94 → 61, battle 40's 403 → 311. No test battle got worse and two more battle-40 seeds now end as expected
(misses 6 → 4). The lane fight is still P0's, and speed is slightly better (lowest scenario 54.4 → 55.4 ticks/s).

The build ran one measurement the trial had not: the 10,000 extended test scenes. There it missed a **fourth bar**,
which you have not accepted:

- In the `corner` family, the largest overlap between two friends while moving rose from 0.132 to 0.157 (as a
  share of their radii). The bar asks for "not worse".
- It comes from one scene of 10,000 (7,006,755: a 3-wide gap, 18 movers). Two units take routes round the same
  corner at the wider margin and meet at tick 93. Every other scene in the family stays at or below 0.111.
- It is caused by `D-H8`: the same scene gives 0.027 without the wider margin.
- The other measured families are equal or better (`lanes` improves, 0.112 → 0.107).

The project's usual limit for this overlap is 0.15, so this one scene goes slightly past it. You asked for "no
structural regressions"; this is one brief overlap in one test scene, not a deadlock or a stall, but it is a
regression the bars caught, so it is your call.

Options:

- **(a) Ship `D-H8`, accepting the fourth bar too.** The patches are ready (`~/scratch/hz-dh8b/patches/`); the build
  needs only its goldens re-recorded and the package gate. Amendment 25's two trials then start on top of it.
- **(b) Keep it withheld (default).** B-300 stays open; Amendment 25's trials wait or are re-planned without `D-H8`.
- **(c) Withhold it and plan a fix for the converging routes first.** Two routes rounding one corner would keep
  apart. That is a new trial with its own bars; `D-H8` would ship with it.

**Recommendation:** (a). It halves the showcase's wall contacts you asked about, the one bad scene is a brief
overlap with no stall, and Amendment 25's trials (which in prototype cut the showcase's wall contacts from 98 to 12)
build on it.

## Answer

(a) Ship `D-H8`, accepting the fourth bar too — agreed. Re-record goldens, run the package gate, and land `D-H8` (one brief 0.157 overlap out of 10,000 extended corner scenes with no stall/deadlock and 9,999 scenes <= 0.111 is acceptable for halving showcase wall contacts and improving battles), then proceed with Amendment 25's two follow-up trials.


- Closed 2026-12-06: `D-H8` landed on branch `hz-dh8-land` (from `hz-a24-build` `60c83485`): the patches as
  `c24e30ff` and `305b48ab`, goldens re-recorded in `4bd15cf8`, all four missed bars recorded as accepted by the owner
  in plan `2026-11-28-unified-crowd-horizon` §24.15. Re-confirmed on the new base without tuning: showcase exact
  touches 94 → 61, battle 40's 403 → 311, no flag, stall or deadlock rise, the lane fight still P0's. B-300 stays open
  for Amendment 25's two trials.
