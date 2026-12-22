# Q0266: May a still unit give way to an enemy body that can never move?

- **Asked:** 2026-12-21 (building agent `cleanroom-wp9`, plan `docs/plans/2026-12-20-cleanroom-movement.md` Amendment 15, A15-6)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline (not the default) separates two overlapping units by their mobility; a still unit (idle,
waiting, or anchored on its target) has mobility 0 against an enemy, and an enemy that can never move (Hold Position,
sieged, an immobile unit) has mobility 0 too. Until now such a pair was left overlapping (enemies never push). In the
melee surround scenes an anchored attacker is slid round its own target by its friends (D-ε3) into a neighbouring
immobile enemy and then stays inside it: enemy overlap 0.175 of the radius sum on validation seed 9,600,002 against
the bar of 0.10 (the prototype's enemies can be pushed, so it never shows this). WP-C7 now lets the still unit alone
give way, as it gives way to terrain: an anchored attacker by sliding round its own target, which keeps its range
exactly; the immovable enemy never moves. With it every surround bar passes (evidence §6).

Options:

- **(a) Recommended:** keep A15-6: a still unit gives way alone to an immovable enemy body (the enemy is treated like
  terrain; it never moves and pushes no moving unit).
- **(b)** Leave such pairs overlapping (the strict reading of "enemies never push"); the surround bar on 9,600,002
  then fails and B-417 would record the overlap.

## Answer

Owner (2026-12-21): a unit should not be carried into an enemy at all. Prohibit it: friends' slide (D-ε3) and their pressing stop at an enemy body, as at a wall. If prohibiting makes no scenario worse, keep it. If it makes another scenario worse, accept the default (a) (the still unit gives way alone to the immovable enemy) and add an item to the to-do list (`docs/milestone.md`, "Later") to investigate later. Do not debug or tune the algorithm for this: either the prohibition makes no scenario worse, or the default is accepted.

## Resolution

The prohibition was built, measured once and not kept: it makes one scenario worse. Default (a) stays (2026-12-22, branch
`cleanroom-contact`), and `docs/milestone.md`, "Later", has the item.

**What was built.** After each push between friends, a unit that ended inside an enemy body was put back to the enemy's
edge, or to where it had stood if it was an anchored attacker. Its friends then gave way to it, as to a unit held by a
wall.

**How it was judged.** The limits were written down before the build existed. One of them was that no scene outside
`surround` and `firing` may have more than 1.2× the reversals. Both arms ran all eleven harness sets (346 cases) on the
same tree, with Q0265's rule in both.

| | Default (a) | Prohibition |
|---|---|---|
| `t_chase` reversals (worst unit) | 106 (11) | **157 (16)**, 1.48× |
| Largest enemy overlap in `surround`, validation seeds (bar 0.10) | 0.070 | 0.000 |
| The same on seed 9,600,002 | 0.035 | 0.000 |
| `surround` reversals per 1,000 unit-ticks, all sets | 3.24 | 3.26 |
| `surround` fill time, all sets | 270.7 s | 264.5 s |
| Bar rows failed | none new | none new |

`t_chase` is a report-only scene of the adversarial list, so no bar failed. It still got worse, and the owner's limit is
that no scenario may. Nothing was traced or tuned.
