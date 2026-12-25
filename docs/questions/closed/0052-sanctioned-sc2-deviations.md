# Q0052: Are these six differences from StarCraft II sanctioned?

- **Asked:** 2026-11-05 (in chat, by the orchestrator)
- **Blocking:** no
- **Default until answered:** treat them as listed.

## Question

Under the standing rule [Q0051](0051-sc2-mechanics-standing-rule.md), plan
[`2026-11-05-sc2-deviation-fixes`](../../plans/2026-11-05-sc2-deviation-fixes.md) §4 lists six items as sanctioned
or as not deviations: S-1 configurable supply cap (default 200), unlimited selection, spectator zoom, RON data files
instead of StarCraft II's editor data; S-2 splash hits cloaked units (StarCraft II does this too); S-3 the
turn-before-move tolerance of one tick's turn (the data has none); S-4 a move to an unreachable point walks to the
nearest reachable one (StarCraft II does too); S-5 25 ticks per Faster second with whole-tick rounding; S-6 original
names, lore and looks.

## Answer

Owner (chat, 2026-11-05): "Confirmed." (followed by the refinement quoted in Q0051's Answer)

## Resolution

2026-11-05. S-1 to S-6 are sanctioned. Closed.

## Addendum (2026-11-20): movement contact deviations from Q0092

Sanctioned by the owner's answer to [Q0092](0092-movement-contact-redesign.md), option (a), for plan
`docs/plans/2026-11-20-contact-solver.md`:

- **D-α:** friendly bodies may overlap briefly, within the contact solver's tolerances (about 5 % of the radius sum
  while moving, 1 % at rest), which are authored in data. Never with enemies or terrain.
- **D-β:** moving friends push each other by priority, as a data switch.
- **D-γ:** the concave is reached by choosing a free slot on the weapon-range arc, not by a surround-walk mode.

## Addendum (2026-11-23): an attacking melee unit may be nudged along its ring, from Q0095

Sanctioned by the owner's answer to [Q0095](0095-engaged-units-nudged-sideways.md), option (b), for plan
`docs/plans/2026-11-20-contact-solver.md`:

- **D-δ:** allies who need room may nudge an attacking unit sideways along its attack ring. The data switch
  defaults to on. The unit is never pushed out of attack range and never by enemies. A unit on Hold Position is
  never nudged. With the switch off, StarCraft II's rule (attacking units are not pushed) applies.

## Addendum (2026-11-25): an attacker snapshot lasts at most 1 second, from Q0112

Sanctioned by the owner's answer to [Q0112](0112-attacker-snapshot.md), option 2(c), for plan
`docs/plans/2026-11-24-attacker-snapshot.md` (Amendment 1):

- **S-snapshot-cap:** an unseen attacker's snapshot ends when its struck player sees the spot or the attacker, as in
  StarCraft II 5.0.14, and also at most 1 second (25 ticks) after the strike that made or last refreshed it. The cap
  is authored in `assets/catalog/units.ron` (`attack_snapshot_cap_ticks`); leaving it out gives the game's rule.
  Presentation only: no battle outcome, replay or checksum depends on it.

## Addendum (2026-11-26): attacking units are never nudged under the Gated pipeline, from Q0121

Sanctioned by the owner's answer to [Q0121](0121-nudge-under-new-movement.md), option (a), for plan
`docs/plans/2026-11-27-gated-movement.md`:

- **D-δ retired under `Gated`:** under the `Gated` pipeline no ally moves an attacking or holding unit, as in
  StarCraft II. D-δ stays in force under `Solver` until that pipeline is deleted (the plan's WP5).

## Addendum (2026-12-01): rally card entries keep positional keys, from Q0115

Sanctioned by the owner's answer to [Q0115](0115-rally-card-keys.md), option (a), for plan
`docs/plans/2026-11-25-rallies.md` (recorded by plan `docs/plans/2026-12-01-rallies-and-smart-command.md` D-5, which
removes B-214 from the bug register):

- **S-rally-keys:** the rally card entries take the key of the card position they land on, like every other entry.
  StarCraft II 5.0.14's standard keys are Y (rally) and G (worker rally).
  Changed 2026-12-25 after playtest 9 (F4): the position moved when a hall morphed, so its old key started another
  morph. The two entries now have one key and one place on every structure, comma and period beside the Cancels.

## Addendum (2026-11-27): units with no rally leave toward the map's centre, from Q0140

Sanctioned by the owner's answer to [Q0140](0140-unit-exit-placement.md), for plan
`docs/plans/2026-12-01-rallies-and-smart-command.md` (Amendment 1, which closes B-167):

- **S-exit-order:** when a production structure has no rally, its new unit's exit search starts at the spot on the
  building's perimeter nearest the centre of the map and proceeds clockwise from there, then to wider rings if
  blocked. The centre is the map's width and height halved, in fixed point; equally near spots go to the one first
  in the ring's clockwise walk from its minimum corner. With a rally, the spot nearest the rally is tried first, as
  before. The owner's reasoning: a deliberate fairness departure from StarCraft II, where fixed-side spawning gives
  asymmetric advantages by spawn position and base placement; orienting unrallied spawns to the map's centre makes
  symmetric spawn positions behave identically and sends units out facing the battlefield rather than against a back
  edge.

## Addendum (2026-12-15): six unsourced behaviours kept, from Q0225

Accepted as recorded minor deviations by the owner's answer to
[Q0225](0225-accept-unsourced-items-as-deviations.md), option (b) (open-bug survey
`docs/evidence/2026-12-15-open-bug-survey.md` P-6). Each keeps today's behaviour, stays in the bug register of
`DESIGN.md` §4 as a kept minor deviation, and is reopened and planned against its source if a StarCraft II 5.0.14
source (a replay, an editor test, a reference) appears:

- **B-5:** damage point and backswing do not hold an automatically attacking unit beyond what the attack itself
  models.
- **B-89:** the Liberator analogue's anti-air weapon is a hull weapon, not one turning on the `Liberator` turret.
- **B-96:** an order queued behind a switch into an anchoring mode stays at the front of the anchored unit's queue.
  This also covers B-176's queued `Move`; its non-queued `Move` is refused (plan
  `docs/plans/2026-11-23-stance-checked-orders.md` Amendment 1).
- **B-315:** Blink and Shadow Stride ignore their teleport's `TeleportFlags TestCliff`.
- **B-339:** a permanently cloaked unit (the Dark Templar analogue) is concealed from its creation, warp-in included.
- **B-351:** `PeonDisableCollision` on Terran and Protoss builds is not modelled.

## Addendum (2026-12-16): `Horizon`'s `cross` give-ups kept, from Q0229

Accepted as a recorded minor deviation by the owner's answer to [Q0229](0229-b189-cross-no-heading-rule.md),
option (c), which closes B-189's `cross` part in the bug register of `DESIGN.md` §4 (the row stays open for `gap`):

- **B-189 `cross`:** under `Horizon`, a walker whose `Move` crosses an oncoming group at a steep angle (the
  development range's θ 135° scenes) may be carried back by the group's contact shares and give its order up after
  the 10 s stall rule, where a StarCraft II 5.0.14 unit would get through. Plan
  `docs/plans/2026-11-28-unified-crowd-horizon.md` traced it (§49–§51; evidence §10.62–§10.64): the give-ups are
  head-on knots and lone walkers swept along a wide group's front by the equal-priority contact shares (D-β). Trial R
  (`D-H21`, §50) stopped, and the best successor, `D-H22` (§51), reached the crowded families and could not be
  narrowed without a fitted threshold (Q0162). No rule is planned; changing D-β (Q0229 (b)) would reopen it.


## Addendum (2026-12-20): clean-room movement rule changes, from Q0260

Sanctioned by the owner's answer to [Q0260](0260-cleanroom-movement.md), item 3 (DESIGN.md §4 of
`docs/research/movement-cleanroom/` in full), for plan `docs/plans/2026-12-20-cleanroom-movement.md`. They apply under
the clean-room pipeline (`MovementPipeline::Cleanroom`), the default since 2026-12-21 (Q0274 (a)), and so are in force
in place of D-α, D-β and D-δ; under the other pipelines nothing changes. Unchanged and firm: a unit on Hold Position is never moved
by anyone, and enemies never push each other.

| ID | Deviation | Replaces |
|---|---|---|
| **D-ε1** | Two *moving* friends may overlap by up to 12 % of their radius sum; every other pair (idle, waiting, anchored, holding, enemy) is resolved to exact contact. Peaks above 12 % for a few pair-ticks inside tight chokes are accepted (terrain wins over separation). | D-α (about 5 % moving, 1 % at rest) |
| **D-ε2** | Push order is decided by *state* first — Hold Position > anchored attacker > moving > idle/waiting ("idle units lose") — and by the authored per-type push priority only between friends of equal state. | the uniform per-type priority |
| **D-ε3** | A friend may only slide an anchored attacker *around its target at constant range* (never radially), at most 0.04 world units per tick when the pusher is not itself anchored. | D-δ (nudge along the ring within the weapon band) |
| **D-ε4** | Friends moving the same way (intent directions within 60°, the one ahead not more than 15 % slower) *yield* and match the speed of the one ahead instead of pushing it; other moving friends push equally. | D-β (moving friends push by priority) |
| **D-ε5** | Melee units are given explicit, distinct attack places (and standing rows behind them) by a shared engagement field; StarCraft II is believed (low confidence) to surround emergently. | D-γ's free slot on the weapon-range arc |
| **D-ε6** | Routes are planned on what the player *believes* the terrain is (structures it has seen); StarCraft II is believed (low confidence) to path on the true map. A route found blocked on discovery is replanned. | — |

## Addendum (2026-12-21): `Horizon` keeps D-4 strict beneath walk-under targets, from Q0255

Accepted as a recorded minor deviation by the owner's answer to
[Q0255](0255-b313-press-in-beneath-walk-under-targets.md), option (b), which closes B-313 in the bug register of
`DESIGN.md` §4:

- **B-313:** under `Horizon`, an attacking unit does not yield to an arriving ally of equal priority (rule D-4), also
  when both fight targets that a unit can stand beneath, so battle 26's first wave of zerglings seals the outer face
  of the colossus formation and later zerglings circle round it, where `Solver`'s contact solver presses engaged
  zerglings inward ("`Solver` over-pushes"). Battle 26's winner shift (the zerglings win 5 of 24 development seeds
  under `Horizon` against 15 under `Solver`) is a close-matchup effect (charter §8), not a stall. Guard 1's battle-26
  bar is restated at `Horizon`'s own figures (the fixed floors of `horizon_guard_tests.rs`), and the relative form
  does not return. The same pattern with burrowed targets that a unit can stand on is accepted too. Horizon plan
  Amendment 62's rule D-H31 (trial O) is cancelled (S-H174).
