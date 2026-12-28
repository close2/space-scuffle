# Current Milestone

Charter §8: work serves the milestone named here, or fixes something the owner reported.

## Milestone 2: a match between two people over a network

**Done when** two people on two computers play a full match against each other, from hosting and joining to the result
screen on both.

- One player hosts, the other joins by address (Q0282). Both clients run the same simulation in lockstep (plan
  `docs/plans/2026-12-22-lockstep-multiplayer.md`, crate `lockstep`).
- Built and on `main` since 2026-12-25: hosting, joining, the match itself, pause, surrender, leaving, a lost connection
  and the result. Played between two client windows on one machine.

**Untested, and what is left to do:**

- two computers, over a home network and over the internet;
- a router with a forwarded port (IPv4) or an opened one (IPv6), and the system's firewall prompt;
- the client on a real Windows or macOS computer. On GitHub's machines, without a real graphics card, it builds, passes
  the network tests, has the same content identity as on Linux and draws the setup screen, a match and a battle, on
  macOS with its fight (2026-12-26, `client-platforms.yml`, started by hand). Untested there: a real graphics card
  (Vulkan on Windows; only Direct3D 12 was tried), its speed,
  mouse and keyboard, a whole match, and a match between two systems.

**Not in scope until this is done:** searching for differences from StarCraft II, new media work the owner has not asked
for, new gate or process tooling, and other ways for two players to find each other (Q0282 leaves them for later).

## Done

- **Milestone 1, a skirmish against a computer opponent:** done 2026-12-25, called by the owner (Q0290).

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
- **Group-level route finding (Q0296).** Armies leave a turning ramp nearly in single file. Finding one route for a whole
  group is looked at after the network milestone; nothing lands before that, and the branch `ramp-file` stays unlanded.
