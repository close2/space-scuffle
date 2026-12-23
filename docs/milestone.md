# Current Milestone

Charter §8: work serves the milestone named here, or fixes something the owner reported.

## Milestone 1: a skirmish against a computer opponent

**Done when** the owner can start the client, pick a faction and a map, and play a full skirmish against a scripted
computer opponent that builds an economy, produces an army and attacks, to a victory or defeat screen.

- The opponent issues `PlayerCommand`s like a player; the simulation gains no special cases for it.
- Its build orders are data under `assets/`, not Rust (charter §3.3).
- One week, one visible step: first an opponent that mines and builds workers, then production, then attacks.

**Also in scope:** finishing the cleanroom ground movement, without further measurement trials. The movement code it
replaced is deleted (2026-12-22, WP-C10).

**Not in scope until this is done:** searching for differences from StarCraft II, new media work, and new gate or
process tooling.

## Next: multiplayer over deterministic lockstep

Two clients play the same match over a network. Started 2026-12-23 at the owner's request, beside milestone 1; it stays off
`main` until the owner calls milestone 1 done (plan `docs/plans/2026-12-22-lockstep-multiplayer.md`).

## Later (owner's to-do list, not now)

Items the owner wants kept but not worked on during the current milestone.

- **Clean-room movement cost (Q0261).** The `64²`, 12-spawner throughput row costs 1.44× the instructions of the movement
  code it replaced
  (route-field builds for spawned units). A structure placed in an army's path costs one tick of 71–117 ms on a 128²
  map and 230–248 ms on 256² (a 40 ms tick budget); nothing bounds such single-tick spikes yet.
- **Friends carrying a unit into an enemy (Q0266).** Friends that slide or press a unit can
  push it into an enemy body (at most 0.070 of the radius sum in the validation scenes, bar 0.10). Stopping the push at the
  enemy, as at a wall, removes the overlap, but `t_chase` then has 1.48× the direction reversals (106 → 157). Find out why
  before trying it again.
