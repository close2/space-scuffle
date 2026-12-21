# Current Milestone

Charter §8: work serves the milestone named here, or fixes something the owner reported.

## Milestone 1: a skirmish against a computer opponent

**Done when** the owner can start the client, pick a faction and a map, and play a full skirmish against a scripted
computer opponent that builds an economy, produces an army and attacks, to a victory or defeat screen.

- The opponent issues `PlayerCommand`s like a player; the simulation gains no special cases for it.
- Its build orders are data under `assets/`, not Rust (charter §3.3).
- One week, one visible step: first an opponent that mines and builds workers, then production, then attacks.

**Also in scope:** finishing the cleanroom ground movement and deleting the movement code it replaces, without
further measurement trials.

**Not in scope until this is done:** searching for differences from StarCraft II, new media work, and new gate or
process tooling.

## Next: multiplayer over deterministic lockstep

Two clients play the same match over a network. Not started.
