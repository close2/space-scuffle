# Q0213: How should bar B-2 of the cliff-movers plan be settled after its wall-clock re-measurement failed?

- **Asked:** 2026-12-11 (plan [`2026-12-10-cliff-walkers-and-jumpers`](../../plans/2026-12-10-cliff-walkers-and-jumpers.md) Amendment 2; evidence [`2026-12-10-cliff-movers`](../../evidence/2026-12-10-cliff-movers.md) §WP3, "Bar B-2 and the matchup matrix")
- **Blocking:** no.
- **Default until answered:** (a).

## Question

Cliff walking and jumping (WP3) touches every terrain query of movement. Bar B-2 lets the busiest benchmark row
(`64x64, 400`) lose at most 5 % of its ticks per second against `main`. It was measured twice by wall clock on the
shared development host, and failed both times: −9.1 %, then, alternating three runs each, −3.0 %, −30.4 % and
−22.1 % (median −22.1 %). The host was busy throughout (1-minute load 56 to 184 on 16 cores), and rows the change
does not reach moved as much, so the numbers cannot tell a real cost from load. The plan's stop rule S-C4 allowed
one re-measurement, so the build stopped before its package gate. Every row stays above real time.

- **(a)** Measure B-2 again by instruction counts (callgrind, which load does not change), per tick on
  `64x64, 400`, base against the build, with the same 5 % bar, and keep the profile. Within 5 %: B-2 passes. Above
  it: the profile picks an optimisation round, measured the same way once more. *Default.*
- **(b)** Wait for a quiet host (1-minute load below 16) and repeat the wall-clock measurement once.
- **(c)** Accept the measured loss as a known cost of the mechanic and merge.

**Recommendation:** (a). It is the method another plan already used for throughput on this host, and it fixes the
bar before the run, so nothing is tuned to the result.

## Answer

(a) Re-measure bar B-2 by callgrind instruction counts per tick on `64x64, 400` with the 5 % bar — agreed (2026-12-12).
