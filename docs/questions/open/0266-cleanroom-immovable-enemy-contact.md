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
