# Q0199: When a Baneling analogue's Building Attack is switched off while it runs at a structure it picked itself, does it keep going?

- **Asked:** 2026-12-08 (plan [`2026-12-07-autocast-toggle`](../../plans/2026-12-07-autocast-toggle.md) Amendment 1, D-r4; B-306)
- **Blocking:** no. Either answer is one branch in `decide_acquisition`.
- **Default until answered:** (a).

## Question

In 5.0.14 the Baneling only attacks structures by itself while its Enable Building Attack switch is on. An attack you order on a structure always works. Amendment 1 builds that switch. The game data swap the Baneling's weapon when the switch changes, but do not say what happens to an automatic attack on a structure that is already under way.

- **(a) It stops (default).** The automatic attack ends at the next acquisition: the unit takes the best enemy unit in range, or its attack-move resumes. An attack the player ordered on the structure is never affected.
- **(b) It keeps the target it already has** until that attack ends. Only new choices exclude structures.

**Recommendation:** (a). It is what a player switching off expects, and it keeps one rule for every automatic target: it is only ever what the weapon may acquire.

## Answer

(a) It stops at the next acquisition — agreed. Player-ordered attacks on structures are unaffected, while automatic target acquisition reflects the weapon switch immediately.


## Resolution (orchestrator, 2026-12-09)

Acted on: the Baneling switch build (`b306-build`) built default (a). No change.
