# Q0221: How is the cost of exact channel choice judged, and may it exceed the 2 % throughput bar?

- **Asked:** 2026-12-14
- **Blocking:** no
- **Default until answered:** (d), judge the ceiling on the throughput rows themselves (plan Amendment 1)

## Question

Plan `docs/plans/2026-12-14-partial-knowledge-navigation.md` replaces TA*'s visit cap (B-154, B-286, B-267) by dominance
pruning with a safety ceiling `NAV_TA_STAR_STATE_EXPANSIONS`. Its D-3 derived that ceiling from the request corpus (7,680
requests) and the bench's TA* share. Round A's measurements (evidence §1.8–§1.9) stopped it under S-N6:

- By the corpus formula, the exact search would cost 5.9 % (ceiling 16) to 26.2 % (ceiling 512) on `showcase_canyon`, against
  the 2 % bar; no ceiling of 16 or more fits. The ceiling also binds on 0.8–11.2 % of corpus requests at every value tried.
- Measured on the `showcase_canyon` row itself, a prototype needs fewer expansions than today's cap, its ceiling never binds,
  routes and checksum are unchanged, and the whole cost is the new funnel's: +1.14 % per tick, inside the bar. The
  `64x64, 400` row spends 0 % in TA*.

The choices:
- **(a)** Accept a cost up to a stated Y % for routes that are never longer than a known shorter one.
- **(b)** Keep the bar and the corpus-derived ceiling it allows, reporting uncertified passes as a kept deviation (the plan's
  original default; it admits no useful ceiling).
- **(c)** Keep today's visit cap; B-154, B-286 and B-267 stay open.
- **(d)** Judge the ceiling on the throughput rows directly: the largest ceiling whose measured cost stays within the 2 % bar on
  every row S-N5 names, with the corpus requests where it still binds counted and reported as a kept deviation. **Default.**

## Answer

(d) Judge the ceiling on the throughput rows directly (largest ceiling staying within the 2 % bar on every S-N5 row, reporting corpus binding as a kept deviation) — agreed (2026-12-15).
