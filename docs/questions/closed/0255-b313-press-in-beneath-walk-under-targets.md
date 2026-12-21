# Q0255: May arriving zerglings press engaged zerglings deeper beneath a colossus (B-313)?

- **Asked:** 2026-12-19
- **Blocking:** no
- **Default until answered:** (a). The Horizon planner writes rule D-H31 as a trial (Amendment 62), with the bars
  in evidence [`2026-12-19-b313-trace`](../../evidence/2026-12-19-b313-trace.md) §5. Nothing is built before
  the trial runs.

## Question

In battle 26 (100 zerglings against 6 colossi), the zerglings win 5 of 24 development seeds under `Horizon` and 15
of 24 under `Solver`. The trace in evidence `2026-12-19-b313-trace` shows why:

- Zerglings can stand beneath a colossus, since it does not collide with small ground units.
- Under `Horizon`, a zergling that is attacking cannot be pushed by an arriving zergling. This is rule D-4, the
  SC1/SC2 push-priority rule: an attacking unit does not yield to an ally of equal priority.
- So the first wave seals the outer face of the colossus formation, and later zerglings circle round it.
- `Solver` lets the arrivals push the first wave inward, beneath and between the colossi. More zerglings get into
  range sooner, the first colossus dies 15 ticks earlier, and the advantage compounds.

Your existing rule says allies may nudge attackers only within their weapon band. Pushing a zergling deeper
beneath its colossus stays within its band, so it fits that rule. It still makes an exception to D-4 for this one
case.

- **(a) Allow it (recommended):** an attacking ally yields to an equal-priority arrival when both fight targets
  they can stand beneath. Every other pair keeps D-4, Hold Position never moves, and enemies never push. It is
  trialled once against pre-registered bars and stopped if any bar fails.
- **(b) Keep D-4 strict:** record the gap as accepted. B-313 closes as "`Solver` over-pushes", and guard 1 keeps
  its fixed floor for good.

## Answer


(b) Keep D-4 strict (owner, 2026-12-21). B-313 closes as a recorded minor deviation ("`Solver` over-pushes"; battle 26's winner shift is a close-matchup effect, charter §8), and guard 1 is restated at `Horizon`'s own figures. Owner's reasoning: both rules are sensible, attack as soon as possible (do not walk to the centre of the attack area) and attacking units block. The same pattern may appear with burrowed targets that a unit can stand on; it is accepted there too.

## Resolution

2026-12-21. Option (b), as answered. Done in the commit that closes this file (branch `q-close-1221b`):

- `DESIGN.md` §4 row B-313 is a **kept minor deviation** ("`Solver` over-pushes"; battle 26's winner shift is a
  close-matchup effect, charter §8), and it is listed in the addendum of 2026-12-21 of
  [`0052-sanctioned-sc2-deviations`](0052-sanctioned-sc2-deviations.md).
- Guard 1 is restated at `Horizon`'s own figures. The battle-26 floors of `horizon_guard_tests.rs`
  (`BATTLE_26_ENGAGED_FLOOR` 0.3344, `BATTLE_26_STRIKES_FLOOR` 28.39) already are trial K′'s figures, which the trace
  measured as 0.3345 and 28.40 on `batch-1219a` `99e5e3b7` (the test "passes by 0.0001 and 0.01", evidence
  `2026-12-19-b313-trace` §1); raising them to the trace's rounded figures would fail the test, so the constants are
  unchanged and their rustdoc now says the floor stays for good and the relative form does not return (Q0255 (b)).
- Horizon plan Amendment 62 (§66) is closed: trial O (`WP115`–`WP116`, rule `D-H31`) is cancelled by `S-H174`, and the
  plans README row says so. The gate-boundary plan's window no longer waits for it.
- The same pattern with burrowed targets that a unit can stand on is accepted as well (the owner's note).
