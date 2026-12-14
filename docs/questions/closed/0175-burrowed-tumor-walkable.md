# Q0175: Should units walk over a burrowed Creep Tumor, as in StarCraft II?

- **Asked:** 2026-12-03 (creep plan `2026-12-02-creep` WP-T, As built AB-35)
- **Blocking:** no
- **Default until answered:** (b). The Creep Tumor analogue (`moss_seedpod_dome`) blocks its one cell for ground
  movement for its whole life, like any other structure, and is recorded as a minor deviation.

## Question

In 5.0.14 a Creep Tumor blocks its cell only while it is being built (15 seconds). Once it burrows, its footprint
(`Footprint1x1Underground`) leaves the ground walkable, and only other structures (and other tumors) are kept off
its cell. In our game a structure always cuts its cells out of the navigation mesh and the ground grid, so a burrowed
tumor stays a one-cell obstacle. Tumors are spread over the map, so armies would steer round many small posts on
creep.

Options:

- **(a) Make burrowed tumors walkable.** A later package gives a structure mode (or a structure row) a footprint that
  refuses building but not walking, and switches the tumor's cells when it burrows: changes in `sim_map` (cell flags
  and the navigation mesh rebuild on burrow), new hashed map state and a schema step. It moves no shipped world today,
  because no shipped scenario fields a Swarm side, but it touches movement code that Horizon and the solver read.
- **(b) Keep the one-cell obstacle (default).** No further work; the difference is recorded in the plan and in the
  bug register's B-63a row.

**Recommendation:** (a) once a Swarm side is playable (swarm media plan WP-S), because tumors are numerous in real
Zerg play; (b) until then.

## Answer

(a) Make burrowed tumors walkable — agreed. Schedule this with or right after Swarm media (WP-S, approved in Q0173) so burrowed Creep Tumors use a build-blocked, walk-allowed footprint (`Footprint1x1Underground` semantics) and do not turn creep into an obstacle course for armies.

## Resolution

Acted on (a) by plan [`2026-12-15-swarm-playable`](../../plans/2026-12-15-swarm-playable.md) D-8 (built in its WP4):
a structure mode may declare `footprint: Some(Underground)` (5.0.14 `Footprint1x1Underground`). When the Creep
Tumor analogue's burrow reaches its footprint section, its cell becomes walkable again and keeps refusing building
and other tumors. The new hashed `PlacedStructure::ground_open` takes checksum schema 93. The section time is a
verify item, with Q0226 U-63 as its default. Scheduled with the Swarm start on interim placeholders, as Q0223 (b) and
Q0182's answer ask. Closed 2026-12-15 by the planning agent of branch `plan-swarm`; creep plan AB-35's walking clause
closes when WP4 merges.
