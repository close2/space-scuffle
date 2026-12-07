# Q0188: Should a mineral field that mines out unseen still block your routes until you see it gone?

- **Asked:** 2026-12-07 (bug register B-153; plan `2026-12-02-small-fixes-round` Amendment 1 triage)
- **Blocking:** no
- **Default until answered:** (b). Today's behaviour stays and is recorded as a minor difference: when a field mines
  out, the navigation mesh opens its cells for every player at once.

## Question

When a mineral field mines out, our navigation mesh is rebuilt and its cells open for every player's routes at once,
including players who cannot see it (`crates/sim_map/src/navmesh/mod.rs`, resources are treated as public). A
destroyed structure is handled the same way. We have not found a 5.0.14 source saying whether a player who has not
seen the field disappear keeps routing round it.

Options:

- **(a) Per-player knowledge.** Each player's routes keep going round a field until that player sees it gone.
  This needs a per-player mask of known terrain in every route request (`sim_map` and `sim_core`), a full plan, and
  moves checksums.
- **(b) Keep today's behaviour (default).** All routes follow the truth at once; record it as a minor difference.

**Recommendation:** (b). It rarely matters in play, and (a) costs a mask in every route request for an unsourced rule.

## Answer

(b) Keep today's behaviour — agreed for mineral fields and for now.

**Owner note (buildings / lifted Terran structures, 2026-12-07):** Buildings have the same unseen-navmesh issue, and for buildings (e.g. a Terran player lifting/moving a building in the fog) per-player route knowledge could matter more than for mined-out mineral fields; keep that in mind if/when building lift-off or per-player terrain knowledge is revisited.


**Closed (orchestrator, 2026-12-07):** (b) applied: today's behaviour stays, recorded as a minor difference in B-153's register row together with the owner's note on buildings (lifted Terran structures), so per-player route knowledge is reconsidered if building lift-off or per-player terrain knowledge is planned.
