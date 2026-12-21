# Q0238: An Attack clip for the Repair Shuttle (its Heal)

- **Asked:** 2026-12-16 (plan [`2026-12-16-heal-and-repair`](../../plans/2026-12-16-heal-and-repair.md) Amendment 1)
- **Blocking:** no. Generating media costs money, so the build does not do it without an answer.
- **Default until answered:** (a).

## Question

The Repair Shuttle (the Medivac analogue) now heals its own Biological units. The plan meant it to play its Attack
clip while it heals, as the Welder Drone plays its welding arc while it repairs. But the shuttle's shipped atlas has
only Idle and Walk clips: its catalog row has carried an Attack prompt ("a concentrated emerald nanite healing beam")
for a while, and no clip was ever generated. The project never fakes media (charter §1.2), so for now the shuttle
keeps its hover (Idle) or flight (Walk) look while it heals; the HUD's order line names its target.

- **(a) Next media batch (default).** The shuttle's Attack clip joins the media pipeline's next g3 batch from its
  existing prompt; when its atlas authors Attack, a small follow-up lets every healer show Attack while it restores.
- **(b) Generate now.** A small media package generates and bakes the one clip before anything else.
- **(c) Never.** Healers keep their motion look; the follow-up is dropped.

**Recommendation:** (a): the heal already works and shows in the HUD; one clip is cheapest in a batch.

## Answer

(b) Generate now: a small media package generates and bakes the one clip before anything else (owner, 2026-12-21).
