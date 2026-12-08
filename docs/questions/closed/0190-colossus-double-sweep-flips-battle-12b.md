# Q0190: The Colossus double-sweep fix (B-18) flips matrix battle 12b. Fix it anyway and restate the battle?

- **Asked:** 2026-12-07 (bug register B-18; held since plan Amendment 13, §9.3)
- **Blocking:** no
- **Default until answered:** (b). B-18 stays held; the Colossus analogue keeps striking a unit on its line once per
  shot.

## Question

In StarCraft II 5.0.14 a Colossus shot is two sweeps, and a unit on the line is struck by both. Ours strikes it once
per shot. The fix is small, but it changes who wins matrix battle 12b, so it was held.

Charter §8 says a close-battle flip caused by better *movement* is restated instead of blocking the fix. B-18 is a
combat-value fix toward 5.0.14, not a movement change, so that allowance doesn't clearly cover it.

Options:

- **(a) Fix it and restate battle 12b**, as the charter does for movement flips: the battle's expectation is
  rewritten to the measured winner, with a trace showing both sweeps strike.
- **(b) Keep it held (default).**

**Recommendation:** (a). It makes the unit match 5.0.14. The flip comes from correct damage, not broken behaviour.

## Answer

(a) Fix `B-18` and restate battle 12b — agreed. **Standing rule clarification:** genuine bug fixes toward 5.0.14 always allow restating affected matrix battles (not only movement fixes), with a trace showing the corrected behaviour.


## Closed (orchestrator, 2026-12-07)

Acted on: a planning agent writes the B-18 amendment to plan `2026-11-05-sc2-deviation-fixes` (re-diagnosed on today's `main`), with battle 12b's restatement and its trace; an implementation agent builds it. The standing rule (bug fixes toward 5.0.14 may restate affected matrix battles, each with a trace) applies to later plans too.

## Resolution

Fixed by commit `12f8408e` (plan `2026-11-05-sc2-deviation-fixes` Amendment 30): an area is searched once per strike,
so the Colossus analogue's two sweeps strike a unit on the line twice per shot. Battle 12b is restated with its trace
(the colossus wins 6 of 20 seeds, both sides die on 3, the marauders win 11), and under the standing rule battle 26 is
restated with its own trace (the colossi win 16 of 20). Evidence `2026-11-05-sc2-deviation-fixes` §21.
