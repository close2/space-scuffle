# Q0168: Horizon's last fix round fixed one cause but not the other: ship it, or try once more?

- **Asked:** 2026-12-02 (plan `2026-11-28-unified-crowd-horizon` §16.13, stop rule S-H19)
- **Blocking:** no
- **Default until answered:** Horizon does not merge and HZ-C2 stays unplayed. Meanwhile a planner writes Amendment 13,
  a second form of the "backed" rule. It is judged on development and extended-development (XD) seeds only, under bars
  fixed before it is built. Nothing is merged and no held-out seed is played until you answer.

## What happened

Under Q0165 (b), round WP23 built the three fixes the diagnosis named. Each was judged against bars written in
advance, on development seeds only.

- **Corner slide limited (`D-H7o`): kept.** It fixes the 0.46-per-tick wall-corner slide (B-276).
  - Every other development row is unchanged or better.
  - Battles, matchups, golden replays and speed are unchanged (the slowest scene projects 55.8 ticks per second; the
    floor is 54).
- **Backed-up units count as unable to move (`D-H7m`): reverted.**
  - It was by far the strongest fix: on the 9,860 XD one-wide-gap scenes, those over 0.15 fell from 29 to 1.
  - But it made one development `gap` scene worse: 0.107 → 0.108, against the advance bar of "no worse than 0.107".
  - Traced cause: the rule as written lets a unit's "backed" state flip on and off between solver passes. Making
    it stick would be a new variant, which our rules forbid without a new amendment.
  - The pile-up behind an unreachable gap (B-275) therefore stays open.
- **Stop on bumping an arrived squadmate (`D-H7n`): not built.** It depends on `D-H7m`.

With only the corner fix kept, XD `gap` still has **19** scenes over 0.15, against the advance bar of 5. Stop rule
S-H19 says HZ-C2 is then not played and you decide.

For scale, on the same kind of scenes the shipped movement (`Solver`) had 243 of 1,000 scenes over 0.15 and a worst of
0.834. Horizon with the corner fix has about 2 per 1,000 and a worst of 0.216.

## Options

- **(a) Ship now.**
  - Horizon, with the corner fix, merges as the shipped movement, after its package gate.
  - B-275 stays registered as an open bug and is fixed on `main` afterwards (Amendment 13, development seeds only);
    `Solver` stays selectable.
  - HZ-C2 stays unspent for that later fix's final check.
- **(b) One more round (default).**
  1. Amendment 13: a "backed" state that does not flip within a tick, derived from the traced mechanism, not from
     failing scenes.
  2. Same bars, development and XD only.
  3. If it passes, play HZ-C2 once and merge if it agrees.

  Cost: about a day. Risk: every extra round on the same bars invites fitting, which you asked us to avoid.
- **(c) Something else.**

**Recommendation: (a).**
- The remaining tail existed before both fix rounds and is about a hundred times rarer than in the shipped movement.
- Horizon's gains on every other row are large: no allies pushed out of weapon range, roughly a sixth of the enemy
  pushes, and far less overlap in big battles.
- The B-275 fix can follow on `main` with HZ-C2 still unspent to confirm it honestly.
- (b) is also sound if you want the registered bar met before Horizon ships.

## Answer

(a) Ship now — agreed. Merge Horizon with the corner-slide fix (`D-H7o`) as the shipped movement (keeping `Solver` selectable), keep B-275 registered as an open bug to fix on `main` via Amendment 13, and keep `HZ-C2` unspent to validate that follow-up cleanly.

## Resolution

Carried out as (a). The merge of `horizon-wp24` brings in:
- the crates of `horizon-fix` `ebb50cda`: Horizon with `D-H7o`, selected in `movement_rules.ron`, with `Solver` still
  selectable. Its package gate was green on f51e846b.
- the docs of Amendment 13 and `WP24`'s As built (§17.11, evidence §10.17).

`WP24`'s latched second form was meanwhile tried on development and XD seeds under the default: 0 scenes over 0.15,
but 10 give-ups on development `gap` against the bar of 7. It was reverted under S-H22. B-275 stays open, to be fixed
on `main` per §17.9, and HZ-C2 stays unspent for that fix's final check. Closed 2026-12-02 by the orchestrator.
