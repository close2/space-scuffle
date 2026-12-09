# Q0195: Six engine details of 5.0.14 transports that no data field states (U-4 to U-9)

- **Asked:** 2026-12-08 (plan [`2026-12-07-transport-unload-cadence`](../../plans/2026-12-07-transport-unload-cadence.md) Amendment 1, A1.14; B-314, B-309)
- **Blocking:** no. Each default is a one-rule change with its own test.
- **Default until answered:** the defaults below, as the build will make them.

## Question

Amendment 1 of the transport plan builds the moving self-unload and the load order from your Q0193 notes, plus the Command Center, Planetary Fortress and Overlord transports. The game data and the wiki mirror do not settle these details:

- **U-4.** What ends a self-targeted Unload All besides emptying? *Default: `Stop`, a ground-targeted Unload All At, and any load order involving the carrier end it. `Move`, Attack-Move, Patrol and Hold Position do not.*
- **U-5.** After a self-targeted Unload All, does a Shift-queued Move start at once (the drops continue on the way), or wait until the transport is empty? *Default: it starts at once.*
- **U-6.** When a passenger boards after another has left, does it leave after everyone loaded before it (load order), or take the freed slot? *Default: load order.*
- **U-7.** Does Load SCVs pick the nearest SCVs within 8 of the Command Center's edge, mining ones included, up to the free room? Can a Command Center with SCVs inside upgrade to an Orbital Command, and if so, do they pop out? *Default: nearest first, every SCV that can board; the upgrade is refused until it is empty.*
- **U-8.** When a Command Center (or Bunker) dies with units inside and there is no room around it, do they still come out? *Default: those with no ground die with it.*
- **U-9.** The Command Center and Bunker set no unload period. Does everyone come out on the same game step? *Default: yes.*

A check in the editor's unit tester would settle them:

1. Load a Medivac with 4 Marines in a known order.
2. Order Unload All on the Medivac itself, then give Move, Stop and Shift-Move in turn.
3. Load 5 SCVs into a Command Center and Unload All.
4. Kill a Command Center with SCVs inside against a wall.

Options:

- **(a) Keep the defaults.**
- **(b) Correct any of U-4 to U-9.** Say which, and what the game does.

**Recommendation:** (a), unless you know the engine differs.

## Answer

(a) Keep the defaults (U-4 to U-9) — agreed. The defaults match SC2 transport behaviour closely, and refusing Orbital Command upgrade while SCVs are aboard (U-7) avoids accidental unit loss.


## Resolution (orchestrator, 2026-12-09)

Acted on: the defaults U-4 to U-9 are what transport plan Amendment 1 built (branch `transport2-build`, merging now). No change.
