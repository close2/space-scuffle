# Q0265: May two overlapping enemy units that are both standing still be pushed apart?

- **Asked:** 2026-12-20 (building agent cleanroom-wp7b, plan `docs/plans/2026-12-20-cleanroom-movement.md`
  Amendment 14, A14-2)
- **Blocking:** no
- **Default until answered:** (a)

## Question

The clean-room pipeline's contact layer keeps the owner rule "enemies never push": a unit that is not moving is never
moved by an enemy, and since B-416 (fixed in the same round) that holds even when the moving enemy is held against a
wall. One case is left that the prototype resolves on purpose. When two enemy units **overlap and neither of them is
moving** (both idle, waiting or attacking in place, for example after one walked into the other and stopped, or after
both were placed overlapping), neither is pushing the other, but nothing would ever part them. The prototype then
separates them evenly, half each, and the Rust port does the same. No development or validation scene shows a
difference either way, because enemies rarely end up overlapping.

Options:

- **(a) Recommended:** keep the prototype's rule. Two standing, overlapping enemies separate evenly. Neither is
  pushing, and a permanent overlap would look like a bug.
- **(b)** Never move a standing unit because of an enemy, even then. The two stay overlapped until one of them moves.
- **(c)** Separate them, but only the unit that arrived last moves (this needs a new per-unit field).

## Answer

Owner (2026-12-21): try (c) first: the unit that arrived last backs out fully, and the unit already standing there is never moved. If (c) does not work out, (a) or (b) is acceptable; then add an item to the to-do list (`docs/milestone.md`, "Later") to investigate later.

## Resolution

Built as option (c) on branch `cleanroom-contact` (2026-12-22), under the clean-room pipeline. Of two overlapping
enemies that both stand, the one that arrived last backs out by the whole overlap, and the one already standing there
is never moved.

- **Arrival.** The new hashed field `CleanroomMemory::standing` holds where a unit stands and since which tick
  (checksum schema 100). A unit arrives anew whenever it wants to move or its position changes for any reason: its own
  walk, a friend's push, an unload, a teleport, its creation.
- **Tie.** Two that arrived on the same tick are told apart by id: the higher one, created later, backs out.
- **Unchanged.** Terrain still wins: a late arrival whose way out is a wall stays where the wall holds it. An enemy that
  can never move (Hold Position, sieged) stays even when it arrived last (Q0266 covers that pair).

**Measured** (same tree, before and after): all eleven harness sets (`dev`, `tricky`, `movers`, `orders`, `p23`, `big`
and the five validation seeds, among them 9,600,002) are byte-identical, so every bar stands unchanged. The rule does act
in `golden_replay_cleanroom`: from tick 288 an attacker stands 0.0003 inside the target that was there before it, and now
it alone backs out.

Tests: the `contact.rs` unit tests (who moves, whatever the ids and modes; ties; a wall behind the late unit; an
immovable enemy), the property test `the_first_to_stand_is_never_displaced_by_later_enemies`, and the world test
`a_standing_unit_is_not_moved_by_an_enemy_put_on_top_of_it_later`.
