# Q0193: How does a 5.0.14 transport unload in motion? Three engine details no data field states

- **Asked:** 2026-12-08 (plan [`2026-12-07-transport-unload-cadence`](../../plans/2026-12-07-transport-unload-cadence.md) §13; built on `main` `90f58576`)
- **Blocking:** no. The build uses the defaults below; each is reversible by a one-line change (plan D-9).
- **Default until answered:** the three defaults below, as built.

## Question

The transport unload build (B-65) gives transports the game's drop cadence: one passenger every 18 ticks, and
Unload All At flies to a point and drops as it arrives. Research in the game data and the wiki mirrors did not settle
three behaviours of the engine itself:

- **U-1.** After an unload has started, does a later Move end it, or does the transport keep dropping as it flies?
  *Default: the Move ends it; passengers still aboard stay aboard.*
- **U-2.** Does Unload All At drop from 3 away on the way in, or stop 3 short of the point? Is the 3 measured from
  the transport's edge or centre? Does pointing it at the transport itself unload in place?
  *Default: it flies to the point, drops from 3 measured from the edge, and pointing at itself unloads in place.*
- **U-3.** In which order do passengers leave, and does a transport with no ground below ever give up?
  *Default: by unit id; it gives up after 50 ticks in reach (today's rule).*

If you can check in the StarCraft II editor's unit tester: load a Medivac with 8 Marines in a known order, issue
Unload All At to a point 15 away and watch where and when each lands; repeat with a Move issued after the first
drop; repeat over a cliff.

Options:

- **(a) Keep the defaults** (as built).
- **(b) Correct any of U-1 to U-3**: say which and how; each is a one-line change with its test.

**Recommendation:** (a) unless you know the engine differs.

## Answer

(a) Keep the defaults — agreed.

**Verified SC2 5.0.14 notes (for completeness):**
- **U-1 / U-2:** Ground-targeted `Unload All At` flies to the point, stops, and unloads, and a later `Move` cancels it (matching the built default). Self-targeted `Unload All` (clicking the transport itself) drops continuously while flying and is not cancelled by a later `Move`.
- **U-3:** Unloads sequentially by cargo slot/load order; the 50-tick give-up guard over unpathable terrain is fine.

## Resolution (orchestrator, 2026-12-08)

Acted on: the built defaults stay for U-1 to U-3 (ground-targeted `UnloadAt` flies to the point, a later `Move` ends it, and there is a 50-tick give-up). The owner's 5.0.14 notes name two behaviours the build does not have. Both are filed together as **B-314** in `DESIGN.md` §4 for a follow-up note:

- Self-targeted Unload All drops continuously while the transport flies and is not cancelled by a later `Move`. The build unloads in place, and `Move` replaces it.
- Passengers leave in load order (cargo slot). The build uses ascending `EntityId`.
